use std::{ops::Deref, slice, sync::Arc};

use anyhow::{Context, anyhow, ensure};
use axum::extract::State;
use gdrive::gvfs::GvfsRootName;
use lexe_api::{
    budget::{ClientPk, models::UpdateBudgetParams},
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
            ListNwcClientResponse, ListNwcClients, NostrSignedEvent,
            UpdateNwcClientRequest, UpdateNwcClientResponse,
        },
    },
    revocable_clients::{
        models::{
            CreateRevocableClientRequest, CreateRevocableClientResponse,
            GetClientInfoResponse, ListRevocableClients,
            ListRevocableClientsResponse, UpdateClientResponse,
            UpdateClientWithBudgetRequest,
        },
        scopes::Permission,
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
        CounterpartyReserve, CreateInvoiceCaller, PayCaller,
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
    nwc::{self, NwcClient, NwcClientData},
};

pub(super) async fn node_info(
    State(state): State<Arc<RouterState>>,
) -> LxJson<NodeInfo> {
    let channels = state.channel_manager.list_channels();
    LxJson(lexe_ln::command::node_info(
        state.version.clone(),
        state.measurement,
        state.user_pk,
        &state.channel_manager,
        &state.peer_manager,
        &state.wallet,
        &state.chain_monitor,
        &channels,
        Some(state.lsp_info.lsp_fees()),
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
        auto_withdraw_paused,
        auto_withdraw_threshold,
        preferred_fiat_currency,
    } = req;

    // The current implementation of auto-withdrawal closes channels, so
    // require both `Permission::CloseChannel` and `Permission::PayOnchain` for
    // setting the auto-withdraw destination or threshold, or resuming
    // auto-withdrawal.
    // TODO(nicole): remove CloseChannel once we use ShutdownScript or splicing
    let sets_destination = matches!(auto_withdraw_destination, Some(Some(_)));
    let sets_threshold = matches!(auto_withdraw_threshold, Some(Some(_)));
    let resumes = auto_withdraw_paused == Some(false);
    if sets_destination || sets_threshold || resumes {
        let require_for_auto_withdraw = |permission: Permission| {
            auth.require(permission).map_err(|e| {
                let msg = format!(
                    "Setting an auto-withdraw destination or threshold, or \
                     resuming auto-withdrawal, requires the {permission} \
                     permission"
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
                    "Setting an auto-withdraw destination or threshold, or \
                     resuming auto-withdrawal, requires a client with no \
                     spending limit"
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
        let auto_withdraw_paused = auto_withdraw_paused
            .unwrap_or(locked_settings.auto_withdraw_paused);
        let auto_withdraw_threshold = auto_withdraw_threshold
            .unwrap_or(locked_settings.auto_withdraw_threshold);
        let preferred_fiat_currency =
            preferred_fiat_currency.or(locked_settings.preferred_fiat_currency);
        UserSettings {
            auto_withdraw_destination,
            auto_withdraw_paused,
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
) -> Result<LxJson<SignMsgResponse>, NodeApiError> {
    let sig = state
        .keys_manager
        .sign_message(&req.msg)
        .map_err(NodeApiError::command)?;
    Ok(LxJson(SignMsgResponse { sig }))
}

pub(super) async fn open_channel(
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<OpenChannelRequest>,
) -> Result<LxJson<OpenChannelResponse>, NodeApiError> {
    let RouterState {
        lsp_info,
        peer_manager,
        persister,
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
        persister,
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
        amount_msat: req.fallback_amount.map(|amount| amount.msat()),
        invoice_signable_hash: req.invoice.0.signable_hash(),
        partner_pk: req.partner_pk,
        partner_prop_fee: req.partner_prop_fee,
        partner_base_fee_msat: req.partner_base_fee.map(|fee| fee.msat()),
        fee_limit_msat: req.fee_limit.map(|fee| fee.msat()),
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
    let caller = PayCaller::UserNode {
        lsp_info: &state.lsp_info,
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
        amount_msat: req.fallback_amount.map(|amount| amount.msat()),
        invoice_signable_hash: req.invoice.0.signable_hash(),
        partner_pk: req.partner_pk,
        partner_prop_fee: req.partner_prop_fee,
        partner_base_fee_msat: req.partner_base_fee.map(|fee| fee.msat()),
        fee_limit_msat: req.fee_limit.map(|fee| fee.msat()),
    };
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayCaller::UserNode {
        lsp_info: &state.lsp_info,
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
    let ldk_route = req
        .ldk_route
        .as_ref()
        .map(|continuation| {
            let invoice = req
                .invoice
                .as_ref()
                .context("`ldk_route` requires `invoice`")?;
            let aad = LdkRouteAad {
                amount_msat: Some(req.amount.msat()),
                invoice_signable_hash: invoice.0.signable_hash(),
                partner_pk: None,
                partner_prop_fee: None,
                partner_base_fee_msat: None,
                fee_limit_msat: req.fee_limit.map(|fee| fee.msat()),
            };
            continuation
                .as_route_and_validate(&state.continuation_mac_key, &aad)
        })
        .transpose()
        .map_err(NodeApiError::command)?;
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayCaller::UserNode {
        lsp_info: &state.lsp_info,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
        user_pk: &state.user_pk,
    };
    lexe_ln::command::pay_offer(
        req,
        caller,
        ldk_route,
        &state.router,
        &state.channel_manager,
        &state.offers_handler,
        &state.payments_manager,
        &state.network_graph,
        &state.chain_monitor,
        auth.client_pk(),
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
    let amount_msat = req.amount.msat();
    let fee_limit_msat = req.fee_limit.map(|fee| fee.msat());
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayCaller::UserNode {
        lsp_info: &state.lsp_info,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
        user_pk: &state.user_pk,
    };
    let preflight = lexe_ln::command::pay_offer_preflight(
        req,
        caller,
        &state.router,
        &state.channel_manager,
        &state.offers_handler,
        &state.payments_manager,
        &state.network_graph,
        &state.chain_monitor,
        auth.client_pk(),
    )
    .await
    .map_err(NodeApiError::command)?;
    let aad = LdkRouteAad {
        amount_msat: Some(amount_msat),
        invoice_signable_hash: preflight.invoice.0.signable_hash(),
        partner_pk: None,
        partner_prop_fee: None,
        partner_base_fee_msat: None,
        fee_limit_msat,
    };
    Ok(LxJson(PayOfferPreflightResponse {
        amount: preflight.amount,
        fees: preflight.fees,
        route: preflight.route,
        ldk_route: LdkRouteContinuation::from_route_and_sign(
            &preflight.ldk_route,
            preflight.first_hop_fee,
            &state.continuation_mac_key,
            &aad,
        ),
        invoice: preflight.invoice,
    }))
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
        &state.revocable_clients,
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
        &state.revocable_clients,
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
        &state.revocable_clients,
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
    let default_fiat_currency = state.settings.read().await.fiat_currency();
    lexe_ln::command::update_revocable_client(
        &permissions,
        &state.persister,
        &state.payments_manager,
        &state.revocable_clients,
        default_fiat_currency,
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
    let (lightning_balance, _num_usable_channels) =
        lexe_ln::balance::all_channel_balances(
            &state.chain_monitor,
            &channels,
            Some(state.lsp_info.lsp_fees()),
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

/// List the current user's NWC clients.
pub(super) async fn list_nwc_clients(
    State(state): State<Arc<RouterState>>,
    LxQuery(req): LxQuery<ListNwcClients>,
) -> Result<LxJson<ListNwcClientResponse>, NodeApiError> {
    // Pair each client with its budget. Skip clients which somehow have no
    // budget, rather than failing the list.
    let now = TimestampMs::now();
    let mut budget_infos = state.payments_manager.budget_infos().await;
    let mut clients = state
        .nwc_clients
        .lock()
        .await
        .iter()
        .filter(|client| !req.valid_only || client.is_valid_at(now))
        .filter_map(|client| {
            let client_pk = client.client_pk();
            let Some(budget) = budget_infos.remove(&client_pk) else {
                error!("Skipping client {client_pk}, which has no budget");
                return None;
            };
            Some(client.to_nwc_client_info(budget))
        })
        .collect::<Vec<_>>();
    clients.sort_by_key(|client| client.created_at);

    Ok(LxJson(ListNwcClientResponse { clients }))
}

/// Create an NWC client, or replace an existing client with the same
/// `client_nostr_pk` and upsert its budget.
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
    let methods = nwc::validate_grant_methods(req.methods)
        .map_err(NodeApiError::command)?;
    let notification_types = nwc::validate_grant_notification_types(
        req.notification_types,
        &methods,
    )
    .map_err(NodeApiError::command)?;
    auth.require_nwc_create_covered(
        &nwc::required_permissions(&methods),
        req.expires_at,
        &state.revocable_clients.read(),
    )
    .map_err(NodeApiError::from)?;

    let username = state
        .persister
        .read_human_bitcoin_address()
        .await
        .map_err(NodeApiError::command)?
        .hba
        .hba
        .username;

    let now = TimestampMs::now();
    let mut rng = SysRng::new();
    let nwc_client = NwcClient::new(
        &mut rng,
        state.nwc_clients.master_key(),
        state.deploy_env,
        req.client_nostr_pk,
        NwcClientData {
            label: req.label,
            methods,
            notification_types,
            expires_at: req.expires_at,
            is_revoked: false,
            auth_state: req.auth_state,
        },
        now,
    )
    .map_err(NodeApiError::command)?;

    // Check the budget before persisting anything, so that an invalid budget
    // leaves no client behind.
    let client_pk = nwc_client.client_pk();
    let budget_update = UpdateBudgetParams::from(req.budget);
    let default_fiat_currency = state.settings.read().await.fiat_currency();
    state
        .payments_manager
        .check_upsert_budget(
            &client_pk,
            budget_update.clone(),
            default_fiat_currency,
        )
        .await
        .map_err(NodeApiError::command)?;

    // We don't allow more than `MAX_CLIENTS` clients for DoS reasons. Like
    // revocable clients, if we're at the limit, we evict the oldest invalid
    // client(s). Hold the lock through the persist, so that concurrent
    // creates can't exceed the limit.
    let mut nwc_clients = state.nwc_clients.lock().await;
    // Replacing an existing client modifies its grant, so require update
    // permission.
    if nwc_clients.get(&req.client_nostr_pk).is_some() {
        auth.require(Permission::UpdateNwcClient)
            .map_err(NodeApiError::from)?;
    }
    let evicted = nwc_clients
        .evict_invalid(&req.client_nostr_pk, now, NwcClient::MAX_CLIENTS)
        .await
        .map_err(NodeApiError::command)?;

    // Persist the budget first, so the client never exists without one. Also
    // delete the evicted clients' budgets.
    let upserts = Vec::new();
    let deletions = evicted.into_iter().map(ClientPk::Nwc).collect();
    let budget = state
        .payments_manager
        .upsert_budget(
            client_pk,
            budget_update,
            default_fiat_currency,
            upserts,
            deletions,
        )
        .await
        .context("Failed to persist the client's budget")
        .map_err(NodeApiError::command)?;

    let nwc_client = nwc_clients
        .upsert(&mut rng, nwc_client)
        .await
        .map_err(NodeApiError::command)?;

    Ok(LxJson(CreateNwcClientResponse {
        client_info: nwc_client.to_nwc_client_info(budget),
        info_event: NostrSignedEvent {
            event: nwc_client.info_event().clone(),
        },
        relay_url: nwc::relay_url(state.deploy_env).to_owned(),
        lud16: Some(username.lightning_address()),
    }))
}

/// Update an existing NWC client.
pub(super) async fn update_nwc_client(
    auth: VerifiedClientAuthorization,
    State(state): State<Arc<RouterState>>,
    LxJson(req): LxJson<UpdateNwcClientRequest>,
) -> Result<LxJson<UpdateNwcClientResponse>, NodeApiError> {
    if req.changes_grant() {
        auth.require_unlimited_budget(&state.payments_manager)
            .await
            .map_err(NodeApiError::from)?;
    }

    let default_fiat_currency = state.settings.read().await.fiat_currency();
    let mut nwc_clients = state.nwc_clients.lock().await;
    let mut nwc_client = nwc_clients
        .get(&req.client_nostr_pk)
        .context("NWC client not found")
        .map_err(NodeApiError::command)?
        .clone();

    // Validate the budget update before updating the client, so that an
    // invalid budget update leaves the client untouched. Only NWC client
    // creates and updates change NWC budgets, so the lock keeps this valid.
    let client_pk = ClientPk::Nwc(req.client_nostr_pk);
    let budget_has_update = !req.budget.is_noop();
    if budget_has_update {
        state
            .payments_manager
            .check_upsert_budget(
                &client_pk,
                req.budget.clone(),
                default_fiat_currency,
            )
            .await
            .map_err(NodeApiError::command)?;
    }

    let mut rng = SysRng::new();
    let now = TimestampMs::now();
    nwc_client
        .update(&mut rng, state.deploy_env, &req, now)
        .map_err(NodeApiError::command)?;
    auth.require_nwc_update_covered(
        &req,
        &nwc::required_permissions(nwc_client.methods()),
        nwc_client.expires_at(),
        &state.revocable_clients.read(),
    )
    .map_err(NodeApiError::from)?;

    // The client is stored in the DB and its budget in the VFS, so they can't
    // be persisted atomically. Persist the budget first, so that a failed
    // update can't leave an expanded grant with its old budget.
    let budget = if budget_has_update {
        let upserts = Vec::new();
        let deletions = Vec::new();
        state
            .payments_manager
            .upsert_budget(
                client_pk,
                req.budget,
                default_fiat_currency,
                upserts,
                deletions,
            )
            .await
            .context("Failed to persist the client's budget")
            .map_err(NodeApiError::command)?
    } else {
        state
            .payments_manager
            .budget_info(&client_pk)
            .await
            .map_err(NodeApiError::command)?
    };

    let nwc_client = nwc_clients
        .upsert(&mut rng, nwc_client)
        .await
        .map_err(NodeApiError::command)?;
    let client_info = nwc_client.to_nwc_client_info(budget);

    Ok(LxJson(UpdateNwcClientResponse { client_info }))
}
