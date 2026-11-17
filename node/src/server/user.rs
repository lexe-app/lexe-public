use std::{collections::BTreeSet, ops::Deref, slice, sync::Arc};

use anyhow::{Context, anyhow, ensure};
use axum::extract::State;
use gdrive::gvfs::GvfsRootName;
use lexe_api::{
    def::{FiatRatesBackendApi, NodeBackendApi},
    error::{CommonApiError, CommonErrorKind, NodeApiError},
    models::{
        command::{
            BackupInfo, CancelPaymentRequest, CloseChannelPreflightRequest,
            CloseChannelPreflightResponse, CloseChannelRequest,
            CreateInvoiceRequest, CreateInvoiceResponse, CreateOfferRequest,
            CreateOfferResponse, CreatePayerProofRequest,
            CreatePayerProofResponse, DebugInfo, GDriveStatus,
            GetExclusiveAddressResponse, GetFiatRatesRequest,
            GetHumanBitcoinAddressResponse, GetNewPayments,
            GetNextUnusedAddressResponse, GetUpdatedPayments,
            HumanBitcoinAddressV1, ListChannelsResponse, NodeInfo,
            OpenChannelPreflightRequest, OpenChannelPreflightResponse,
            OpenChannelRequest, OpenChannelResponse,
            PayInvoicePreflightRequest, PayInvoicePreflightResponse,
            PayInvoiceRequest, PayInvoiceResponse, PayOfferPreflightRequest,
            PayOfferPreflightResponse, PayOfferRequest, PayOfferResponse,
            PayOnchainPreflightRequest, PayOnchainPreflightResponse,
            PayOnchainRequest, PayOnchainResponse, PaymentCreatedIndexes,
            PaymentIdStruct, SetupGDrive, UpdatePersonalNote,
            UpdateUserSettingsRequest, UpsertCustomHumanBitcoinAddress,
            UpsertHumanBitcoinAddressResponse, UserSettings,
        },
        nwc::{
            CreateNwcClientRequest, CreateNwcClientResponse,
            ListNwcClientResponse, NostrPkStruct, UpdateNwcClientRequest,
            UpdateNwcClientResponse, nip47::NwcMethod,
        },
    },
    revocable_clients::{
        models::{
            CreateRevocableClientRequest, CreateRevocableClientResponse,
            GetClientInfoResponse, ListRevocableClients,
            ListRevocableClientsResponse, UpdateClientResponse,
            UpdateClientWithBudgetRequest,
        },
        scopes::{ClientPermissions, Permission},
    },
    server::{
        LxJson, client_authz::VerifiedClientAuthorization, extract::LxQuery,
    },
    types::{
        Empty,
        continuation::{LdkRouteAad, LdkRouteContinuation},
        payments::{
            BasicPaymentV1, MaybeBasicPaymentV2, VecBasicPaymentV1,
            VecBasicPaymentV2,
        },
        retries::Retries,
        username::UsernameStruct,
    },
    vfs::{self, Vfs, VfsDirectory},
};
use lexe_common::{
    api::{
        auth::BearerAuthToken,
        models::{
            BroadcastedTx, BroadcastedTxInfo, SignMsgRequest, SignMsgResponse,
        },
    },
    constants::{self},
    ln::amount::Amount,
    time::TimestampMs,
};
use lexe_crypto::rng::SysRng;
use lexe_ln::{
    command::{
        CounterpartyReserve, CreateInvoiceCaller, PayInvoiceCaller,
        PayInvoiceRequestInner,
    },
    p2p,
    persister::PaymentsPersisterMethods,
};
use lexe_tokio::task::MaybeLxTask;
use tracing::{error, warn};

use super::RouterState;
use crate::{
    gdrive_setup,
    nwc::{self, MethodGrant, NwcClient, NwcClientData},
};

pub(super) async fn node_info(
    State(state): State<Arc<RouterState>>,
) -> LxJson<NodeInfo> {
    let channels = state.channel_manager.list_channels();
    let caller_is_lsp = false;
    LxJson(lexe_ln::command::node_info(
        state.version.clone(),
        state.measurement,
        state.user_pk,
        &state.channel_manager,
        &state.peer_manager,
        &state.wallet,
        &state.chain_monitor,
        &channels,
        state.lsp_info.lsp_fees(),
        caller_is_lsp,
    ))
}

pub(super) async fn debug_info(
    State(state): State<Arc<RouterState>>,
) -> LxJson<DebugInfo> {
    let utxo_counts = state.wallet.get_utxo_counts();
    let pending_monitor_updates = state
        .chain_monitor
        .list_pending_monitor_updates()
        .values()
        .map(|v| v.len())
        .sum::<usize>();

    LxJson(DebugInfo {
        descriptors: state.descriptors.clone(),
        legacy_descriptors: state.legacy_descriptors.clone(),
        num_utxos: utxo_counts.total,
        num_confirmed_utxos: utxo_counts.confirmed,
        num_unconfirmed_utxos: utxo_counts.unconfirmed,
        pending_monitor_updates: Some(pending_monitor_updates),
    })
}

pub(super) async fn list_channels(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<ListChannelsResponse>, NodeApiError> {
    let channels = state.channel_manager.list_channels();
    lexe_ln::command::list_channels(
        &state.network_graph,
        &state.chain_monitor,
        channels,
    )
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn get_user_settings(
    State(state): State<Arc<RouterState>>,
) -> LxJson<UserSettings> {
    LxJson(state.settings.read().await.clone())
}

pub(super) async fn update_user_settings(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UpdateUserSettingsRequest>,
) -> Result<LxJson<UserSettings>, NodeApiError> {
    let UpdateUserSettingsRequest {
        auto_withdraw_destination,
        auto_withdraw_threshold,
        preferred_fiat_currency,
    } = req;

    // The current implementation of auto-withdrawal closes channels, so
    // require both `Permission::CloseChannel` and `Permission::PayOnchain` for
    // setting the auto-withdraw destination or threshold.
    // TODO(nicole): remove CloseChannel once we use ShutdownScript or splicing
    let sets_destination = matches!(auto_withdraw_destination, Some(Some(_)));
    let sets_threshold = matches!(auto_withdraw_threshold, Some(Some(_)));
    if sets_destination || sets_threshold {
        let require_for_auto_withdraw = |permission: Permission| {
            auth.require(permission).map_err(|e| {
                let msg = format!(
                    "Setting an auto-withdraw destination or threshold \
                     requires the {permission} permission"
                );
                CommonApiError::new(e.kind, msg)
            })
        };
        require_for_auto_withdraw(Permission::CloseChannel)?;
        require_for_auto_withdraw(Permission::PayOnchain)?;

        // A client with a spending limit could escape its budget by
        // pointing auto-withdrawals at an address it controls.
        auth.require_unlimited_budget(&state.payments_manager)
            .await
            .map_err(|e| match e.kind {
                CommonErrorKind::InsufficientScope => CommonApiError::new(
                    e.kind,
                    "Setting an auto-withdraw destination or threshold \
                     requires a client with no spending limit"
                        .to_owned(),
                ),
                _ => e,
            })?;
    }

    // Reject a currency we publish no BTC rate for upfront.
    // TODO(nicole): Hardcoded client-side supported currencies check/CLI flags,
    //               then remove this check
    if let Some(currency) = preferred_fiat_currency {
        let req = GetFiatRatesRequest {
            currency_codes: Some(vec![currency]),
        };
        let fiat_rates = state
            .backend_api
            .get_fiat_rates(req)
            .await
            .map_err(NodeApiError::command)?;
        if !fiat_rates.rates.contains_key(&currency) {
            let err = anyhow!("Unsupported fiat currency: {currency}");
            return Err(NodeApiError::command(err));
        }
    }

    let mut locked_settings = state.settings.write().await;
    let updated = {
        let auto_withdraw_destination = auto_withdraw_destination
            .unwrap_or_else(|| {
                locked_settings.auto_withdraw_destination.clone()
            });
        let auto_withdraw_threshold = auto_withdraw_threshold
            .unwrap_or(locked_settings.auto_withdraw_threshold);
        let preferred_fiat_currency =
            preferred_fiat_currency.or(locked_settings.preferred_fiat_currency);
        UserSettings {
            auto_withdraw_destination,
            auto_withdraw_threshold,
            preferred_fiat_currency,
        }
    };
    updated
        .validate(state.network)
        .map_err(NodeApiError::command)?;

    let retries = Retries::from_count(1);
    state
        .persister
        .persist_json(UserSettings::VFS_FILE_ID.clone(), &updated, retries)
        .await
        .map_err(NodeApiError::command)?;

    // In-memory update only after persist succeeds.
    *locked_settings = updated.clone();

    Ok(LxJson(updated))
}

pub(super) async fn sign_message(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<SignMsgRequest>,
) -> LxJson<SignMsgResponse> {
    let sig = state.keys_manager.sign_message(&req.msg);
    LxJson(SignMsgResponse { sig })
}

pub(super) async fn open_channel(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<OpenChannelRequest>,
) -> Result<LxJson<OpenChannelResponse>, NodeApiError> {
    let RouterState {
        lsp_info,
        peer_manager,
        channel_manager,
        channel_events_bus,
        wallet,
        ..
    } = &*state;

    let OpenChannelRequest {
        user_channel_id,
        value,
    } = req;

    ensure_channel_value_above_min(&value)?;

    let lsp_node_pk = &lsp_info.node_pk;
    let lsp_addrs = slice::from_ref(&lsp_info.private_p2p_addr);

    // Callback ensures we're connected to the LSP.
    let eph_tasks_tx = state.eph_tasks_tx.clone();
    let ensure_lsp_connected = || async move {
        let maybe_task = p2p::connect_peer_if_necessary(
            peer_manager,
            lsp_node_pk,
            lsp_addrs,
        )
        .await
        .context("Could not connect to Lexe LSP")?;

        if let MaybeLxTask(Some(task)) = maybe_task
            && eph_tasks_tx.try_send(task).is_err()
        {
            warn!("(open_channel) Couldn't send task");
        }

        // Return LSP peer details
        peer_manager
            .peer_by_node_id(lsp_node_pk.as_inner())
            .context("counterparty suddenly disconnected?")
    };

    // Open the channel and wait for `ChannelPending`.
    let is_jit_channel = false;
    let push_amount = None;
    lexe_ln::command::open_channel(
        channel_manager,
        channel_events_bus,
        wallet,
        ensure_lsp_connected,
        user_channel_id,
        value,
        lsp_node_pk,
        CounterpartyReserve::Normal,
        (*state.config).clone(),
        is_jit_channel,
        push_amount,
    )
    .await
    .context("Failed to open channel")
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn open_channel_preflight(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<OpenChannelPreflightRequest>,
) -> Result<LxJson<OpenChannelPreflightResponse>, NodeApiError> {
    ensure_channel_value_above_min(&req.value)?;

    lexe_ln::command::open_channel_preflight(&state.wallet, req)
        .await
        .map(LxJson)
        .map_err(NodeApiError::command)
}

/// Check the `open_channel` value against the minimum early so it fails in
/// preflight with a good error message.
fn ensure_channel_value_above_min(value: &Amount) -> Result<(), NodeApiError> {
    let min_value = constants::LSP_USERNODE_CHANNEL_MIN_FUNDING_SATS as u64;
    if value.sats_u64() < min_value {
        return Err(NodeApiError::command(format!(
            "Channel value is below limit ({min_value} sats)"
        )));
    }

    Ok(())
}

pub(super) async fn close_channel(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CloseChannelRequest>,
) -> Result<LxJson<Empty>, NodeApiError> {
    let RouterState {
        lsp_info,
        peer_manager,
        channel_manager,
        channel_events_bus,
        ..
    } = &*state;

    // During a cooperative channel close, we want to guarantee that we're
    // connected to the LSP. Proactively reconnect if necessary.
    let lsp_node_pk = &lsp_info.node_pk;
    let lsp_addrs = slice::from_ref(&lsp_info.private_p2p_addr);
    let eph_tasks_tx = state.eph_tasks_tx.clone();
    let ensure_lsp_connected = |node_pk| async move {
        ensure!(&node_pk == lsp_node_pk, "Can only connect to the Lexe LSP");

        let maybe_task = p2p::connect_peer_if_necessary(
            peer_manager,
            lsp_node_pk,
            lsp_addrs,
        )
        .await
        .context("Could not connect to Lexe LSP")?;

        if let MaybeLxTask(Some(task)) = maybe_task
            && eph_tasks_tx.try_send(task).is_err()
        {
            warn!("(close_channel) Failed to send connection task");
        }

        Ok(())
    };

    lexe_ln::command::close_channel(
        channel_manager,
        channel_events_bus,
        ensure_lsp_connected,
        req,
    )
    .await
    .context("Failed to close channel")
    .map(|()| LxJson(Empty {}))
    .map_err(NodeApiError::command)
}

pub(super) async fn close_channel_preflight(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CloseChannelPreflightRequest>,
) -> Result<LxJson<CloseChannelPreflightResponse>, NodeApiError> {
    lexe_ln::command::close_channel_preflight(
        &state.channel_manager,
        &state.chain_monitor,
        &state.fee_estimates,
        req,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn create_invoice(
    auth: VerifiedClientAuthorization,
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

    lexe_ln::command::create_invoice(
        req,
        &state.user_pk,
        &state.channel_manager,
        &state.keys_manager,
        &state.payments_manager,
        caller,
        state.network,
        auth.client_pk(),
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn pay_invoice(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayInvoiceRequest>,
) -> Result<LxJson<PayInvoiceResponse>, NodeApiError> {
    let aad = LdkRouteAad {
        fallback_amount_msat: req.fallback_amount.map(|amount| amount.msat()),
        payment_hash: req.invoice.payment_hash(),
        partner_pk: req.partner_pk,
        partner_prop_fee: req.partner_prop_fee,
        partner_base_fee_msat: req.partner_base_fee.map(|fee| fee.msat()),
    };
    let ldk_route = req
        .ldk_route
        .as_ref()
        .map(|continuation| {
            continuation
                .as_route_and_validate(&state.continuation_mac_key, &aad)
        })
        .transpose()
        .map_err(NodeApiError::command)?;
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayInvoiceCaller::UserNode {
        lsp_node_pk: &state.lsp_info.node_pk,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
        user_pk: &state.user_pk,
    };
    lexe_ln::command::pay_invoice(
        PayInvoiceRequestInner::from(req),
        caller,
        ldk_route,
        &state.router,
        &state.channel_manager,
        &state.payments_manager,
        &state.network_graph,
        &state.chain_monitor,
        state.lsp_info.lsp_fees(),
        auth.client_pk(),
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn pay_invoice_preflight(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayInvoicePreflightRequest>,
) -> Result<LxJson<PayInvoicePreflightResponse>, NodeApiError> {
    let aad = LdkRouteAad {
        fallback_amount_msat: req.fallback_amount.map(|amount| amount.msat()),
        payment_hash: req.invoice.payment_hash(),
        partner_pk: req.partner_pk,
        partner_prop_fee: req.partner_prop_fee,
        partner_base_fee_msat: req.partner_base_fee.map(|fee| fee.msat()),
    };
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayInvoiceCaller::UserNode {
        lsp_node_pk: &state.lsp_info.node_pk,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
        user_pk: &state.user_pk,
    };
    let preflight = lexe_ln::command::pay_invoice_preflight(
        req,
        caller,
        &state.router,
        &state.channel_manager,
        &state.payments_manager,
        &state.network_graph,
        &state.chain_monitor,
        state.lsp_info.lsp_fees(),
        auth.client_pk(),
    )
    .await
    .map_err(NodeApiError::command)?;
    Ok(LxJson(PayInvoicePreflightResponse {
        amount: preflight.amount,
        fees: preflight.fees,
        route: preflight.route,
        ldk_route: LdkRouteContinuation::from_route_and_sign(
            &preflight.ldk_route,
            preflight.first_hop_fee,
            &state.continuation_mac_key,
            &aad,
        ),
    }))
}

pub(super) async fn create_offer(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CreateOfferRequest>,
) -> Result<LxJson<CreateOfferResponse>, NodeApiError> {
    lexe_ln::command::create_offer(req, &state.channel_manager)
        .await
        .map(LxJson)
        .map_err(NodeApiError::command)
}

pub(super) async fn pay_offer(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayOfferRequest>,
) -> Result<LxJson<PayOfferResponse>, NodeApiError> {
    let caller_is_lsp = false;
    lexe_ln::command::pay_offer(
        req,
        &state.router,
        &state.channel_manager,
        &state.payments_manager,
        &state.chain_monitor,
        &state.network_graph,
        state.lsp_info.lsp_fees(),
        &state.lsp_info.node_pk,
        auth.client_pk(),
        caller_is_lsp,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn pay_offer_preflight(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayOfferPreflightRequest>,
) -> Result<LxJson<PayOfferPreflightResponse>, NodeApiError> {
    let caller_is_lsp = false;
    lexe_ln::command::pay_offer_preflight(
        req,
        &state.router,
        &state.channel_manager,
        &state.payments_manager,
        &state.chain_monitor,
        &state.network_graph,
        state.lsp_info.lsp_fees(),
        &state.lsp_info.node_pk,
        auth.client_pk(),
        caller_is_lsp,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn create_payer_proof(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CreatePayerProofRequest>,
) -> Result<LxJson<CreatePayerProofResponse>, NodeApiError> {
    lexe_ln::command::create_payer_proof(
        req,
        &state.keys_manager,
        &state.payments_manager,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn pay_onchain(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayOnchainRequest>,
) -> Result<LxJson<PayOnchainResponse>, NodeApiError> {
    let response = lexe_ln::command::pay_onchain(
        req,
        state.network,
        &state.wallet,
        &state.tx_broadcaster,
        &state.payments_manager,
        auth.client_pk(),
    )
    .await
    .map_err(NodeApiError::command)?;

    Ok(LxJson(response))
}

pub(super) async fn pay_onchain_preflight(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PayOnchainPreflightRequest>,
) -> Result<LxJson<PayOnchainPreflightResponse>, NodeApiError> {
    lexe_ln::command::pay_onchain_preflight(
        req,
        &state.wallet,
        state.network,
        &state.payments_manager,
        auth.client_pk(),
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::command)
}

pub(super) async fn get_next_unused_address(
    State(state): State<Arc<RouterState>>,
) -> LxJson<GetNextUnusedAddressResponse> {
    let addr = state.wallet.get_next_unused_address().into_unchecked();
    LxJson(GetNextUnusedAddressResponse { addr })
}

pub(super) async fn get_exclusive_address(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<GetExclusiveAddressResponse>, NodeApiError> {
    let addr = state
        .wallet
        .get_exclusive_address()
        .await
        .map_err(NodeApiError::command)?
        .into_unchecked();
    Ok(LxJson(GetExclusiveAddressResponse { addr }))
}

pub(super) async fn get_payments_by_indexes(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<PaymentCreatedIndexes>,
) -> Result<LxJson<VecBasicPaymentV1>, NodeApiError> {
    let ids = req.indexes.into_iter().map(|index| index.id).collect();
    let payments = state
        .persister
        .read_payments_by_ids(ids)
        .await
        .map(|p| p.into_iter().map(BasicPaymentV1::from).collect())
        .map_err(NodeApiError::command)?;
    Ok(LxJson(VecBasicPaymentV1 { payments }))
}

pub(super) async fn get_new_payments(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<GetNewPayments>,
) -> Result<LxJson<VecBasicPaymentV1>, NodeApiError> {
    let payments = state
        .persister
        .read_new_payments(req)
        .await
        .map_err(NodeApiError::command)?;
    Ok(LxJson(VecBasicPaymentV1 { payments }))
}

pub(super) async fn get_updated_payments(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<GetUpdatedPayments>,
) -> Result<LxJson<VecBasicPaymentV2>, NodeApiError> {
    let payments = state
        .persister
        .get_updated_basic_payments(req)
        .await
        .map_err(NodeApiError::command)?;
    Ok(LxJson(VecBasicPaymentV2 { payments }))
}

pub(super) async fn get_payment_by_id(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<PaymentIdStruct>,
) -> Result<LxJson<MaybeBasicPaymentV2>, NodeApiError> {
    let maybe_payment = state
        .persister
        .read_payment_by_id(req.id)
        .await
        .map_err(NodeApiError::command)?;

    Ok(LxJson(MaybeBasicPaymentV2 { maybe_payment }))
}

pub(super) async fn update_personal_note(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UpdatePersonalNote>,
) -> Result<LxJson<Empty>, NodeApiError> {
    state
        .payments_manager
        .update_personal_note(req)
        .await
        .map_err(NodeApiError::command)?;

    Ok(LxJson(Empty {}))
}

pub(super) async fn cancel_payment(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CancelPaymentRequest>,
) -> Result<LxJson<Empty>, NodeApiError> {
    // TODO(max): Enforce that a client can only cancel payments it created
    // itself. Until then, any credential with `CancelPayment` can cancel
    // any pending payment by id; this is safe because canceling can't
    // steal funds.
    state
        .payments_manager
        .cancel_payment(req.id)
        .await
        .map_err(NodeApiError::command)?;

    Ok(LxJson(Empty {}))
}

pub(super) async fn client_info(
    permissions: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<GetClientInfoResponse>, NodeApiError> {
    lexe_ln::command::client_info(
        &permissions,
        &state.revocable_clients.0,
        &state.payments_manager,
        Some(state.user_pk),
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::from)
}

pub(super) async fn list_revocable_clients(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<ListRevocableClients>,
) -> Result<LxJson<ListRevocableClientsResponse>, NodeApiError> {
    let revocable_clients = lexe_ln::command::list_revocable_clients(
        req,
        &state.revocable_clients.0,
        &state.payments_manager,
    )
    .await;
    Ok(LxJson(revocable_clients))
}

pub(super) async fn create_revocable_client(
    permissions: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CreateRevocableClientRequest>,
) -> Result<LxJson<CreateRevocableClientResponse>, NodeApiError> {
    let gateway_proxy_token = state
        .persister
        .mint_long_lived_gateway_proxy_token()
        .await
        .map_err(NodeApiError::command)?;

    let default_fiat_currency = state.settings.read().await.fiat_currency();
    lexe_ln::command::create_revocable_client(
        &permissions,
        state.user_pk,
        Some(gateway_proxy_token),
        &state.persister,
        &state.payments_manager,
        state.eph_ca_cert_der.deref().clone(),
        &state.rev_ca_cert,
        &state.revocable_clients.0,
        default_fiat_currency,
        req,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::from)
}

pub(super) async fn update_revocable_client(
    permissions: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UpdateClientWithBudgetRequest>,
) -> Result<LxJson<UpdateClientResponse>, NodeApiError> {
    lexe_ln::command::update_revocable_client(
        &permissions,
        &state.persister,
        &state.payments_manager,
        &state.revocable_clients,
        req,
    )
    .await
    .map(LxJson)
    .map_err(NodeApiError::from)
}

pub(super) async fn list_broadcasted_txs(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<Vec<BroadcastedTxInfo>>, NodeApiError> {
    let directory = VfsDirectory {
        dirname: vfs::BROADCASTED_TXS_DIR.into(),
    };
    let broadcasted_txs = state
        .persister
        .read_dir_json::<BroadcastedTx>(&directory)
        .await
        .map_err(NodeApiError::command)?;

    let txs = broadcasted_txs
        .into_iter()
        .map(|(_, broadcasted_tx)| {
            let confirmation_block_height = state
                .wallet
                .get_tx_details(broadcasted_tx.txid)
                .and_then(|details| {
                    details.chain_position.confirmation_height_upper_bound()
                });

            let tx_info = BroadcastedTxInfo::from_broadcasted_tx(
                broadcasted_tx,
                state.network,
                confirmation_block_height,
            )?;
            Ok::<_, anyhow::Error>(tx_info)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(NodeApiError::command)?;
    Ok(LxJson(txs))
}

pub(super) async fn backup_info(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<BackupInfo>, NodeApiError> {
    let gdrive_status = state.gdrive_status.lock().await.clone();

    let backup_info = BackupInfo { gdrive_status };

    Ok(LxJson(backup_info))
}

pub(super) async fn setup_gdrive(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<SetupGDrive>,
) -> Result<LxJson<Empty>, NodeApiError> {
    // Hold the lock during setup to prevent concurrent GDrive setups, and avoid
    // setting up GDrive if already set up.
    let mut locked_gdrive_status = state.gdrive_status.lock().await;

    if *locked_gdrive_status == GDriveStatus::Ok {
        return Ok(LxJson(Empty {}));
    }

    let oauth = state.gdrive_oauth_config.as_deref().ok_or_else(|| {
        NodeApiError::command("OAuthConfig required in staging/prod")
    })?;

    let mut rng = SysRng::new();
    let gdrive_client = gdrive::ReqwestClient::new();
    let backend_api = state.persister.backend_api();
    let authenticator = state.persister.authenticator();
    let vfs_master_key = state.persister.vfs_master_key();
    let credentials_result =
        gdrive_setup::exchange_code_and_persist_credentials(
            &mut rng,
            backend_api,
            &gdrive_client,
            oauth,
            &req.google_auth_code,
            authenticator,
            vfs_master_key,
        )
        .await;

    let credentials = match credentials_result {
        Ok(credentials) => credentials,
        Err(err) => {
            *locked_gdrive_status = GDriveStatus::Error(format!("{err:#}"));
            return Err(NodeApiError::command(err));
        }
    };

    let gvfs_root_name = GvfsRootName {
        deploy_env: state.deploy_env,
        network: state.network,
        use_sgx: cfg!(target_env = "sgx"),
        user_pk: state.user_pk,
    };

    let init_result = gdrive_setup::setup_gvfs_and_persist_seed(
        Some(req.encrypted_seed),
        gvfs_root_name,
        backend_api,
        &mut rng,
        authenticator,
        credentials,
        vfs_master_key,
    )
    .await;

    match init_result {
        Ok(_) => *locked_gdrive_status = GDriveStatus::Ok,
        Err(err) => {
            *locked_gdrive_status = GDriveStatus::Error(format!("{err:#}"));
            return Err(NodeApiError::command(err));
        }
    }

    Ok(LxJson(Empty {}))
}

pub(super) async fn get_human_bitcoin_address(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<GetHumanBitcoinAddressResponse>, NodeApiError> {
    state
        .persister
        .read_human_bitcoin_address()
        .await
        .map(LxJson)
        .map_err(NodeApiError::command)
}

pub(super) async fn get_human_bitcoin_address_v1(
    state: State<Arc<RouterState>>,
) -> Result<LxJson<HumanBitcoinAddressV1>, NodeApiError> {
    let resp = get_human_bitcoin_address(state).await?;
    Ok(LxJson(HumanBitcoinAddressV1::from(resp.0)))
}

pub(super) async fn upsert_custom_human_bitcoin_address(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UsernameStruct>,
) -> Result<LxJson<UpsertHumanBitcoinAddressResponse>, NodeApiError> {
    check_hba_claim_min_balance(&state)?;
    let (token, req) = build_upsert_custom_hba_request(&state, req).await?;
    let resp = state
        .persister
        .backend_api()
        .upsert_custom_human_bitcoin_address(req, token)
        .await
        .map_err(NodeApiError::command)?;
    Ok(LxJson(resp))
}

/// Require a minimum total wallet balance to claim or update a custom HBA.
/// Deters mass-claiming of usernames.
fn check_hba_claim_min_balance(
    state: &RouterState,
) -> Result<(), NodeApiError> {
    let channels = state.channel_manager.list_channels();
    let caller_is_lsp = false;
    let (lightning_balance, _num_usable_channels) =
        lexe_ln::balance::all_channel_balances(
            &state.chain_monitor,
            &channels,
            state.lsp_info.lsp_fees(),
            caller_is_lsp,
        );
    let onchain_balance = Amount::try_from(state.wallet.get_balance().total())
        .map_err(NodeApiError::command)?;
    let balance = lightning_balance.total() + onchain_balance;

    let min_balance =
        Amount::from_sats_u32(constants::HBA_CLAIM_MIN_BALANCE_SATS);
    if balance < min_balance {
        return Err(NodeApiError::command(format!(
            "Claiming a custom Human Bitcoin Address requires a total \
             wallet balance of at least {min_balance} sats"
        )));
    }
    Ok(())
}

async fn build_upsert_custom_hba_request(
    state: &RouterState,
    req: UsernameStruct,
) -> Result<(BearerAuthToken, UpsertCustomHumanBitcoinAddress), NodeApiError> {
    let token = state
        .persister
        .get_token()
        .await
        .map_err(NodeApiError::command)?;

    let offer_req = lexe_ln::command::hba_offer_request(&req.username)
        .context("Failed to build HBA offer request")
        .map_err(NodeApiError::command)?;
    let offer =
        lexe_ln::command::create_offer(offer_req, &state.channel_manager)
            .await
            .map_err(NodeApiError::command)?;
    let offer_id = offer.offer.id();

    let req = UpsertCustomHumanBitcoinAddress {
        username: req.username,
        offer: offer.offer,
    };

    // Cache the fresh HBA offer ID so receives to the new offer are labeled
    // with `PaymentKind::HumanBitcoinAddress`.
    state.hba_offer_ids.write().unwrap().insert(offer_id);

    Ok((token, req))
}

/// List all NWC clients for the current user.
///
/// Returns client info without the connection string URI.
pub(super) async fn list_nwc_clients(
    State(state): State<Arc<RouterState>>,
) -> Result<LxJson<ListNwcClientResponse>, NodeApiError> {
    let db_clients = state
        .persister
        .read_db_nwc_clients()
        .await
        .map_err(NodeApiError::command)?;

    // Decrypt each client and pair it with its budget. Skip clients we can't
    // decrypt or which somehow have no budget, rather than failing the list.
    let nwc_master_key = state.persister.nwc_master_key();
    let mut budget_infos = state.payments_manager.budget_infos().await;
    let clients = db_clients
        .into_iter()
        .filter_map(|client| {
            let keys =
                nwc_master_key.derive_keys(client.fields.client_nostr_pk);
            let client = NwcClient::decrypt(
                state.persister.vfs_master_key(),
                keys,
                client,
            )
            .inspect_err(|e| warn!("Failed to decrypt NWC client: {e:#}"))
            .ok()?;
            let client_pk = client.client_pk();
            let Some(budget) = budget_infos.remove(&client_pk) else {
                error!("Skipping client {client_pk}, which has no budget");
                return None;
            };
            Some(client.to_nwc_client_info(budget))
        })
        .collect();

    Ok(LxJson(ListNwcClientResponse { clients }))
}

/// Create a new NWC client.
///
/// Generates keys and returns the connection string.
pub(super) async fn create_nwc_client(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<CreateNwcClientRequest>,
) -> Result<LxJson<CreateNwcClientResponse>, NodeApiError> {
    auth.require_unlimited_budget(&state.payments_manager)
        .await
        .map_err(NodeApiError::from)?;
    NwcClient::check_label(&req.label).map_err(NodeApiError::command)?;

    // Grant only supported methods, each of which the caller could call
    // itself, plus those every client is granted
    let mut methods = req.methods;
    let mut permissions = BTreeSet::new();
    for method in &methods {
        match nwc::method_grant(method) {
            MethodGrant::Always => (),
            MethodGrant::Requires(permission) => {
                permissions.insert(permission);
            }
            MethodGrant::Unsupported => {
                let msg = format!("Unsupported NWC method: {method}");
                return Err(NodeApiError::command(msg));
            }
        }
    }
    // A client granted only `get_info` is useless
    if permissions.is_empty() {
        return Err(NodeApiError::command(
            "Must grant at least one NWC method besides `get_info`",
        ));
    }
    methods.insert(NwcMethod::GetInfo);

    let requested = ClientPermissions {
        scopes: BTreeSet::new(),
        permissions,
    };
    auth.require_nwc_create_covered(
        &requested,
        req.expires_at,
        &state.revocable_clients.0.read().unwrap(),
    )
    .map_err(NodeApiError::from)?;

    let num_clients = state
        .persister
        .read_db_nwc_clients()
        .await
        .map_err(NodeApiError::command)?
        .len();
    if num_clients >= NwcClient::MAX_CLIENTS {
        let max = NwcClient::MAX_CLIENTS;
        return Err(NodeApiError::command(format!(
            "Reached the max of {max} NWC clients; delete one to add another"
        )));
    }

    let username = state
        .persister
        .read_human_bitcoin_address()
        .await
        .map_err(NodeApiError::command)?
        .hba
        .hba
        .username;

    // Create the budget before the client, so that an invalid budget leaves
    // no client behind.
    let now = TimestampMs::now();
    let default_fiat_currency = state.settings.read().await.fiat_currency();
    let budget = state
        .payments_manager
        .new_budget(&req.budget, default_fiat_currency, now)
        .await
        .map_err(NodeApiError::command)?;

    let mut rng = SysRng::new();
    let (nwc_client, connection_string) = NwcClient::new(
        &mut rng,
        state.persister.nwc_master_key(),
        state.deploy_env,
        &username,
        NwcClientData {
            label: req.label,
            methods,
            expires_at: req.expires_at,
        },
        now,
    );

    // Persist the budget first, so the client never exists without one. If
    // persisting the client then fails, its budget is just left unused.
    let upserts = Vec::new();
    let deletions = Vec::new();
    let budget = state
        .payments_manager
        .persist_new_budget(nwc_client.client_pk(), budget, upserts, deletions)
        .await
        .context("Failed to persist the client's budget")
        .map_err(NodeApiError::command)?;

    let fields = nwc_client.encrypt(&mut rng, state.persister.vfs_master_key());
    state
        .persister
        .persist_nwc_client(fields)
        .await
        .map_err(NodeApiError::command)?;

    let info = nwc_client.to_nwc_client_info(budget);
    Ok(LxJson(CreateNwcClientResponse {
        wallet_nostr_pk: info.wallet_nostr_pk,
        client_nostr_pk: info.client_nostr_pk,
        label: info.label,
        connection_string,
        budget: info.budget,
    }))
}

/// Update an existing NWC client's label.
pub(super) async fn update_nwc_client(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UpdateNwcClientRequest>,
) -> Result<LxJson<UpdateNwcClientResponse>, NodeApiError> {
    // Fetch the client from the DB, decrypt, update label, re-encrypt, persist.
    //
    // NOTE: This read-modify-write races other NwcClient writers, e.g. a
    // concurrent `nwc_request` re-signing a stale info event could overwrite
    // the new label.
    let keys = state
        .persister
        .nwc_master_key()
        .derive_keys(req.client_nostr_pk);
    let mut nwc_client = state
        .persister
        .read_nwc_client(keys)
        .await
        .map_err(NodeApiError::command)?;

    nwc_client
        .update_label(req.label)
        .map_err(NodeApiError::command)?;

    let mut rng = SysRng::new();
    let now = TimestampMs::now();
    nwc_client
        .refresh_info_event(&mut rng, now)
        .map_err(NodeApiError::command)?;

    let fields = nwc_client.encrypt(&mut rng, state.persister.vfs_master_key());
    let db_nwc_client = state
        .persister
        .persist_nwc_client(fields)
        .await
        .map_err(NodeApiError::command)?;

    let budget = state
        .payments_manager
        .budget_info(&nwc_client.client_pk())
        .await
        .map_err(NodeApiError::command)?;

    // We build the client info from the plaintext and update the timestamps
    // from the backend response.
    let mut client_info = nwc_client.to_nwc_client_info(budget);
    client_info.updated_at = db_nwc_client.updated_at;
    client_info.created_at = db_nwc_client.created_at;

    Ok(LxJson(UpdateNwcClientResponse { client_info }))
}

/// Delete an NWC client.
// TODO(phlip9): Revoke instead, like revocable clients. Deleting leaves the
// client's budget behind.
pub(super) async fn delete_nwc_client(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<NostrPkStruct>,
) -> Result<LxJson<Empty>, NodeApiError> {
    let token = state
        .persister
        .get_token()
        .await
        .map_err(NodeApiError::command)?;
    state
        .persister
        .backend_api()
        .delete_nwc_client(req, token)
        .await
        .map_err(NodeApiError::command)?;
    Ok(LxJson(Empty {}))
}
