use std::sync::Arc;

use anyhow::Context;
use axum::extract::State;
use lexe_api::{
    error::NodeApiError,
    models::command::{
        CreateInvoiceRequest, CreateInvoiceResponse, NodeCheckAddressRequest,
        NodeCheckAddressResponse, ResyncRequest,
    },
    server::{LxBytes, LxJson, extract::LxQuery},
    types::{Empty, payments::PaymentId},
};
use lexe_common::{
    api::{models::Status, test_event::TestEventOp, user::UserPkStruct},
    ln::hashes::Txid,
    time::TimestampMs,
};
use lexe_ln::{
    background_processor,
    command::{CreateInvoiceCaller, SYNC_TIMEOUT},
    sync::BdkSyncRequest,
    test_event,
};
use tokio::sync::oneshot;

use crate::server::{self, RouterState};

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
    let spk = address.script_pubkey();
    if !state.wallet.is_receive_spk(&spk) {
        return Err(NodeApiError::command(
            "Not one of this wallet's receive addresses",
        ));
    }

    // Sync the address inside the BDK sync task, so that the whole wallet is
    // synced to the tip we return.
    let (bdk_tx, bdk_rx) = oneshot::channel();
    let bdk_sync_req = BdkSyncRequest {
        full_sync: false,
        spk: Some(spk.clone()),
        tx: bdk_tx,
    };
    state
        .bdk_resync_tx
        .try_send(bdk_sync_req)
        .map_err(|_| NodeApiError::command("Failed to retrigger BDK sync"))?;
    tokio::time::timeout(SYNC_TIMEOUT, bdk_rx)
        .await
        .context("BDK sync timed out")
        .map_err(NodeApiError::command)?
        .context("BDK recv errored")
        .map_err(NodeApiError::command)?;

    let (synced_block_height, txids) =
        state.wallet.spk_txids_since(&spk, req.synced_block_height);

    // The post-sync hook misses a receive which confirmed before its last
    // check and which a concurrent send has already spent.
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
    server::nwc::handle_nwc_request(&state, user_pk, &req)
        .await
        .map(LxBytes)
}
