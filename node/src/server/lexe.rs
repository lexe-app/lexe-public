use std::sync::Arc;

use anyhow::Context;
use axum::extract::State;
use bytes::Bytes;
use lexe_api::{
    error::NodeApiError,
    models::{
        command::{
            CreateInvoiceRequest, CreateInvoiceResponse,
            NodeCheckAddressRequest, NodeCheckAddressResponse, ResyncRequest,
        },
        nwc::nip47::{
            NwcError, NwcErrorCode, NwcRequestPayload, NwcResponsePayload,
        },
    },
    server::{LxBytes, LxJson, extract::LxQuery},
    types::{Empty, payments::PaymentId},
};
use lexe_common::{
    api::{models::Status, test_event::TestEventOp, user::UserPkStruct},
    ln::hashes::Txid,
    time::TimestampMs,
};
use lexe_crypto::rng::SysRng;
use lexe_ln::{background_processor, command::CreateInvoiceCaller, test_event};
use tracing::warn;

use crate::{
    nwc::{self, NwcEncryption},
    server::{self, RouterState},
};

pub(super) async fn status(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<UserPkStruct>,
) -> Result<LxJson<Status>, NodeApiError> {
    if state.user_pk == req.user_pk {
        let timestamp = TimestampMs::now();
        Ok(LxJson(Status { timestamp }))
    } else {
        Err(NodeApiError::wrong_user_pk(state.user_pk, req.user_pk))
    }
}

pub(super) async fn resync(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<ResyncRequest>,
) -> Result<LxJson<Empty>, NodeApiError> {
    lexe_ln::command::resync(req, &state.bdk_resync_tx, &state.ldk_resync_tx)
        .await
        .map(LxJson)
        .map_err(NodeApiError::command)
}

pub(super) async fn check_address(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<NodeCheckAddressRequest>,
) -> Result<LxJson<NodeCheckAddressResponse>, NodeApiError> {
    let address = req
        .address
        .require_network(state.network.to_bitcoin())
        .context("Address is for the wrong network")
        .map_err(NodeApiError::command)?;

    let (synced_block_height, txids) = state
        .wallet
        .check_address(&state.esplora, &address, req.synced_block_height)
        .await
        .context("Failed to sync address")
        .map_err(NodeApiError::command)?;
    state
        .payments_manager
        .check_onchain_recvs(&state.wallet, &txids)
        .await
        .context("Failed to check onchain recvs")
        .map_err(NodeApiError::command)?;

    let payment_ids = txids
        .into_iter()
        .map(|txid| PaymentId::OnchainRecv(Txid(txid)))
        .collect();
    Ok(LxJson(NodeCheckAddressResponse {
        payment_ids,
        synced_block_height,
    }))
}

pub(super) async fn wait_bgp_quiescent(
    State(state): State<Arc<RouterState>>,
    LxJson(_): LxJson<Empty>,
) -> Result<LxJson<Empty>, NodeApiError> {
    if cfg!(not(any(test, feature = "test-utils"))) {
        return Err(NodeApiError::command(
            "This endpoint is disabled in staging/prod",
        ));
    }
    background_processor::wait_quiescent(&state.bgp_control_tx)
        .await
        .map(|()| LxJson(Empty {}))
        .map_err(NodeApiError::command)
}

pub(super) async fn test_event(
    State(state): State<Arc<RouterState>>,
    LxJson(op): LxJson<TestEventOp>,
) -> Result<LxJson<Empty>, NodeApiError> {
    test_event::do_op(op, &state.test_event_rx)
        .await
        .map(|()| LxJson(Empty {}))
        .map_err(NodeApiError::command)
}

pub(super) async fn shutdown(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<UserPkStruct>,
) -> Result<LxJson<Empty>, NodeApiError> {
    if state.user_pk == req.user_pk {
        state.shutdown.send();
        Ok(LxJson(Empty {}))
    } else {
        Err(NodeApiError::wrong_user_pk(state.user_pk, req.user_pk))
    }
}

pub(super) async fn create_invoice(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CreateInvoiceRequest>,
) -> Result<LxJson<CreateInvoiceResponse>, NodeApiError> {
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = CreateInvoiceCaller::UserNode {
        lsp_info: &state.lsp_info,
        intercept_scids: &state.intercept_scids,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
    };

    let client_pk = None;
    lexe_ln::command::create_invoice(
        req,
        &state.user_pk,
        &state.channel_manager,
        &state.keys_manager,
        &state.payments_manager,
        caller,
        state.network,
        client_pk,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn nwc_request(
    State(state): State<Arc<RouterState>>,
    LxQuery(UserPkStruct { user_pk }): LxQuery<UserPkStruct>,
    LxBytes(req): LxBytes,
) -> Result<LxBytes, NodeApiError> {
    // Reject accidental nostr events for other users.
    //
    // This may happen if the intended usernode is evicted and another takes its
    // place at the same port. Unlike our gateway-proxied TLS-in-TLS scheme,
    // there is not a consistent connection that prevents this from happening.
    if state.user_pk != user_pk {
        return Err(NodeApiError::wrong_user_pk(state.user_pk, user_pk));
    }

    // Deserialize the nostr::Event
    let req_event: nostr::Event = serde_json::from_slice(&req)
        .context("Failed to decode NWC request event")
        .map_err(NodeApiError::command)?;

    // Verify the event and derive the client's keys. Rejects old replays,
    // expired events, and events not addressed to the client's wallet pk,
    // before we touch the DB.
    let now = TimestampMs::now();
    let nwc_master_key = state.persister.nwc_master_key();
    let keys = nwc::verify_request_event(&req_event, now, nwc_master_key)
        .context("Invalid NWC request event")
        .map_err(NodeApiError::command)?;

    // Fetch the NWC client info
    let mut nwc_client = state
        .persister
        .read_nwc_client(keys)
        .await
        .map_err(NodeApiError::command)?;

    // The stored info event may predate a change to the supported methods,
    // so try to re-sign it here if stale.
    let mut rng = SysRng::new();
    if nwc_client
        .refresh_info_event(&mut rng, now)
        .map_err(NodeApiError::command)?
    {
        let db_fields =
            nwc_client.encrypt(&mut rng, state.persister.vfs_master_key());
        if let Err(e) = state.persister.persist_nwc_client(db_fields).await {
            warn!("Failed to persist refreshed NWC info event: {e:#}");
        }
    }

    // Decrypt+deserialize the inner NWC request
    let encryption =
        NwcEncryption::of_request(&req_event).map_err(NodeApiError::command)?;
    let decrypted_json = nwc_client
        .decrypt_request(encryption, &req_event.content)
        .map_err(NodeApiError::command)?;
    let req_payload =
        serde_json::from_str::<NwcRequestPayload>(&decrypted_json)
            .context("Failed to parse NWC request")
            .map_err(NodeApiError::command)?;

    let res = match encryption {
        NwcEncryption::Nip04 => Err(NwcError {
            code: NwcErrorCode::UnsupportedEncryption,
            message: "NIP-04 is unsupported; use NIP-44".to_owned(),
        }),
        NwcEncryption::Nip44 =>
            server::nwc::handle_nwc_request(&state, &req_payload).await,
    };

    let resp_payload = match res {
        Ok(value) => NwcResponsePayload {
            result_type: req_payload.method,
            result: Some(value),
            error: None,
        },
        Err(error) => {
            warn!("NWC request failed: {error:?}");
            NwcResponsePayload {
                result_type: req_payload.method,
                result: None,
                error: Some(error),
            }
        }
    };

    let resp_json = serde_json::to_string(&resp_payload)
        .expect("NwcResponsePayload serialization cannot fail");

    let resp_content = nwc_client
        .encrypt_response(&mut rng, encryption, &resp_json)
        .map_err(NodeApiError::command)?;

    let resp_event = nwc_client
        .build_response(&mut rng, req_event.id, resp_content)
        .map_err(NodeApiError::command)?;

    let resp_event_bytes = serde_json::to_vec(&resp_event)
        .context("Failed to serialize nostr::Event")
        .map_err(NodeApiError::command)?;

    Ok(LxBytes(Bytes::from(resp_event_bytes)))
}
