//! # Idempotency
//!
//! We don't deduplicate requests, so a method may run more than once for the
//! same request: clients and relays may redeliver an event, clients may retry
//! with a new event after a lost response, and a malicious relay may replay a
//! captured event, even after the node restarts, until it falls outside
//! [`NWC_REQUEST_MAX_CLOCK_SKEW`]. Rather than track seen event ids, which
//! would need a DB write per request to survive restarts, each method must be
//! idempotent or safe to replay:
//!
//! - Read-only methods return current state.
//! - `make_invoice` may create an extra invoice, which just expires unpaid.
//! - Payments must be keyed by payment hash, so a replay finds the existing
//!   payment. A replayed `pay_invoice` should return the original payment's
//!   outcome rather than fail as a duplicate.
//! - Payments without a natural key (e.g. keysend without a client `preimage`)
//!   must derive one from the event id, like `ClientPaymentId`. Event ids are
//!   public, so the derivation must mix in a node secret.
//! - Spending limits must count only new payments, not replays.
//!
//! [`NWC_REQUEST_MAX_CLOCK_SKEW`]: lexe_common::constants::NWC_REQUEST_MAX_CLOCK_SKEW

use std::time::Duration;

use anyhow::Context;
use bytes::Bytes;
use lexe_api::{
    budget::BudgetExceeded,
    error::NodeApiError,
    models::{
        command::CreateInvoiceRequest,
        nwc::{
            NostrPk, NwcListPayments,
            nip47::{
                GetBalanceResponse, GetBudgetResponse, GetInfoResponse,
                ListTransactionsRequest, ListTransactionsResponse,
                LookupInvoiceRequest, MakeInvoiceRequest, NwcError,
                NwcExtension, NwcMethod, NwcRequestPayload, NwcResponsePayload,
                NwcTransaction, NwcTransactionState, NwcTransactionType,
                PayInvoiceRequest, PayInvoiceResponse,
            },
        },
    },
    types::{
        Empty,
        invoice::Invoice,
        payments::{PaymentDirection, PaymentId, PaymentKind, PaymentStatus},
    },
};
use lexe_byte_array::ByteArray;
use lexe_common::{
    api::user::UserPk,
    constants::timeout,
    ln::{amount::Amount, network::Network},
    time::TimestampMs,
};
use lexe_crypto::rng::SysRng;
use lexe_ln::{
    command::{
        CreateInvoiceCaller, InsufficientBalance, PayInvoiceCaller,
        PayInvoiceRequestInner,
    },
    payments::{PaymentV2, outbound::LxOutboundPaymentFailure},
};
use lexe_std::const_assert;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tracing::{Instrument, debug, info_span, warn};

use crate::{
    nwc::{self, MethodGrant, NwcClient, NwcRequest},
    server::RouterState,
};

/// `LxColors.moneyGoUp`
const NODE_COLOR: &str = "14b87d";

/// The max transactions per `list_transactions` page. NWC-05 recommends small
/// pages, and each must fit in [`NwcClient::MAX_RESPONSE_LEN`], even with
/// [`OpaqueMetadata::MAX_LEN`] metadata per transaction.
///
/// [`OpaqueMetadata::MAX_LEN`]: lexe_api::types::payments::OpaqueMetadata::MAX_LEN
const LIST_TRANSACTIONS_MAX_LIMIT: u16 = 10;

/// How long after receiving the request `pay_invoice` waits for its payment
/// to finalize.
const PAY_INVOICE_WAIT: Duration = Duration::from_secs(45);
/// How long after its wait `pay_invoice` may take to read its payment.
const PAYMENT_READ_TIMEOUT: Duration = Duration::from_secs(10);
const_assert!(
    PAY_INVOICE_WAIT.as_secs() + PAYMENT_READ_TIMEOUT.as_secs()
        < timeout::lexe_node_run_api::SERVER_HANDLER_TIMEOUT.as_secs()
);

/// Handle a signed NWC request event for `user_pk`'s node. Returns the signed
/// response event.
pub(super) async fn handle_nwc_request(
    state: &RouterState,
    user_pk: UserPk,
    req: &[u8],
) -> Result<Bytes, NodeApiError> {
    let received = Instant::now();

    // Reject accidental nostr events for other users.
    //
    // This may happen if the intended usernode is evicted and another takes its
    // place at the same port. Unlike our gateway-proxied TLS-in-TLS scheme,
    // there is not a consistent connection that prevents this from happening.
    if state.user_pk != user_pk {
        return Err(NodeApiError::wrong_user_pk(state.user_pk, user_pk));
    }

    // Deserialize the nostr::Event
    let req_event: nostr::Event = serde_json::from_slice(req)
        .context("Failed to decode NWC request event")
        .map_err(NodeApiError::command)?;

    // Look up the client the event claims to be from, then verify and decrypt
    // the event. Rejects old replays, expired events, and events not addressed
    // to the client's wallet pk.
    let client_nostr_pk = NostrPk::from_array(req_event.pubkey.to_bytes());
    let nwc_client = state
        .nwc_clients
        .get(&client_nostr_pk)
        .await
        .context("NWC client not found")
        .map_err(NodeApiError::command)?;
    let now = TimestampMs::now();
    let NwcRequest {
        event_id,
        encryption,
        json,
    } = nwc_client
        .open_request(req_event, now)
        .map_err(NodeApiError::command)?;
    let req_payload = serde_json::from_str::<NwcRequestPayload>(&json)
        .context("Failed to parse NWC request")
        .map_err(NodeApiError::command)?;

    let method = &req_payload.method;
    let span = info_span!("(nwc)", %client_nostr_pk, nwc_method = %method);
    let resp_json = dispatch(state, &nwc_client, &req_payload, now, received)
        .instrument(span)
        .await;

    let mut rng = SysRng::new();
    let resp_content = nwc_client
        .encrypt_response(&mut rng, encryption, &resp_json)
        .map_err(NodeApiError::command)?;

    let resp_event = nwc_client
        .build_response(&mut rng, event_id, resp_content)
        .map_err(NodeApiError::command)?;

    let resp_event_bytes = serde_json::to_vec(&resp_event)
        .context("Failed to serialize nostr::Event")
        .map_err(NodeApiError::command)?;

    Ok(Bytes::from(resp_event_bytes))
}

/// Route a `client`'s decrypted request to its method, if the client is valid
/// and was granted it. Returns the serialized [`NwcResponsePayload`].
async fn dispatch(
    state: &RouterState,
    client: &NwcClient,
    req: &NwcRequestPayload<'_>,
    now: TimestampMs,
    received: Instant,
) -> String {
    let method = &req.method;
    let not_implemented = || {
        let error = NwcError::not_implemented("Method not implemented");
        error_json(method, error)
    };

    if client.is_revoked() {
        let error = NwcError::unauthorized("This connection has been revoked");
        return error_json(method, error);
    }
    if client.is_expired_at(now) {
        let error = NwcError::unauthorized("This connection has expired");
        return error_json(method, error);
    }

    // Unsupported methods are never granted, so report them as unimplemented
    // rather than restricted
    if let MethodGrant::Unsupported = nwc::method_grant(method) {
        return not_implemented();
    }
    if !client.methods().contains(method) {
        let error = NwcError::restricted(format!(
            "This connection isn't granted `{method}`"
        ));
        return error_json(method, error);
    }

    match method {
        NwcMethod::GetInfo => call(req, |p| get_info(state, client, p)).await,
        NwcMethod::GetBalance =>
            call(req, |p| get_balance(state, client, p)).await,
        NwcMethod::GetBudget =>
            call(req, |p| get_budget(state, client, p)).await,
        NwcMethod::PayInvoice =>
            call(req, |p| pay_invoice(state, client, p, received)).await,
        NwcMethod::MakeInvoice =>
            call(req, |p| make_invoice(state, client, p)).await,
        NwcMethod::LookupInvoice =>
            call(req, |p| lookup_invoice(state, p)).await,
        NwcMethod::ListTransactions =>
            call(req, |p| list_transactions(state, p)).await,
        NwcMethod::MakeHoldInvoice
        | NwcMethod::CancelHoldInvoice
        | NwcMethod::SettleHoldInvoice
        | NwcMethod::PayKeysend
        | NwcMethod::LookupPayment
        | NwcMethod::MakeOffer
        | NwcMethod::Pay
        | NwcMethod::Receive
        | NwcMethod::Unknown(_) => not_implemented(),
    }
}

/// Call one NWC method. Parse the params, run `f`, return the serialized
/// [`NwcResponsePayload<R>`] as a string.
async fn call<'a, P, R, F, Fut>(req: &NwcRequestPayload<'a>, f: F) -> String
where
    P: Deserialize<'a>,
    R: Serialize,
    F: FnOnce(P) -> Fut,
    Fut: Future<Output = Result<R, NwcError>>,
{
    let method = &req.method;
    let result = match req.params::<P>() {
        Ok(params) => f(params).await,
        Err(err) =>
            Err(NwcError::other(format!("Invalid {method} params: {err}"))),
    };
    response_json(method, result)
}

/// Serialize the error [`NwcResponsePayload`] to a `method` request.
fn error_json(method: &NwcMethod, error: NwcError) -> String {
    response_json::<()>(method, Err(error))
}

/// Serialize the [`NwcResponsePayload`] to a `method` request.
fn response_json<R: Serialize>(
    method: &NwcMethod,
    result: Result<R, NwcError>,
) -> String {
    let (result, error) = match result {
        Ok(result) => (Some(result), None),
        Err(error) => (None, Some(error)),
    };
    let payload = NwcResponsePayload {
        result_type: method.clone(),
        result,
        error,
    };
    let json = serde_json::to_string(&payload)
        .expect("NwcResponsePayload serialization cannot fail");

    // The client couldn't decrypt it, so ask for less instead
    if json.len() > NwcClient::MAX_RESPONSE_LEN {
        let error = NwcError::other("Response too large; request less");
        return error_json(method, error);
    }

    match payload.error {
        None => debug!("NWC request succeeded"),
        Some(NwcError { code, message }) =>
            warn!("NWC request failed: {code:?}: {message}"),
    }
    json
}

async fn get_info(
    state: &RouterState,
    client: &NwcClient,
    _: Empty,
) -> Result<GetInfoResponse, NwcError> {
    let best_block = state.channel_manager.current_best_block();
    let username = state
        .persister
        .read_human_bitcoin_address()
        .await
        .map_err(NwcError::internal)?
        .hba
        .hba
        .username;
    let lightning_address = username.lightning_address();

    // NIP-47 only supports mainnet, regtest, testnet, and signet.
    let network = match state.network {
        Network::Mainnet => "mainnet",
        Network::Regtest => "regtest",
        Network::Testnet4 => "testnet",
        Network::Testnet3 => "testnet",
        Network::Signet => "signet",
    };

    Ok(GetInfoResponse {
        alias: lightning_address.clone(),
        color: NODE_COLOR.to_owned(),
        pubkey: state.node_pk,
        network: network.to_string(),
        block_height: best_block.height,
        block_hash: best_block.block_hash,
        methods: client.methods().iter().cloned().collect(),
        extensions: nwc::extensions(
            client.methods(),
            client.notification_types(),
        )
        .iter()
        .map(NwcExtension::to_string)
        .collect(),
        notifications: client.notification_types().iter().cloned().collect(),
        lud16: Some(lightning_address),
    })
}

/// The client's Lightning balance: what it could send if it paid an invoice,
/// capped at its remaining budget, so it's what the client can actually spend.
async fn get_balance(
    state: &RouterState,
    client: &NwcClient,
    _: Empty,
) -> Result<GetBalanceResponse, NwcError> {
    let channels = state.channel_manager.list_channels();
    let caller_is_lsp = false;
    let (lightning_balance, _num_usable_channels) =
        lexe_ln::balance::all_channel_balances(
            &state.chain_monitor,
            &channels,
            state.lsp_info.lsp_fees(),
            caller_is_lsp,
        );
    let max_sendable = lightning_balance.max_sendable;

    let budget = state
        .payments_manager
        .bitcoin_budget_info(&client.client_pk())
        .await
        .map_err(NwcError::internal)?;
    let balance = budget
        .map_or(max_sendable, |budget| max_sendable.min(budget.spendable));

    Ok(GetBalanceResponse {
        balance_msat: balance.msat(),
    })
}

/// The client's budget, with a fiat budget priced in bitcoin at the current
/// rate.
async fn get_budget(
    state: &RouterState,
    client: &NwcClient,
    _: Empty,
) -> Result<GetBudgetResponse, NwcError> {
    let budget = state
        .payments_manager
        .bitcoin_budget_info(&client.client_pk())
        .await
        .map_err(NwcError::internal)?
        .map(nwc::into_nwc_budget);
    Ok(GetBudgetResponse { budget })
}

/// Pay an invoice, waiting for the payment to finish, since the response
/// needs its preimage. Waits until [`PAY_INVOICE_WAIT`] after the request was
/// `received`, so we respond within the handler timeout.
async fn pay_invoice(
    state: &RouterState,
    client: &NwcClient,
    req: PayInvoiceRequest,
    received: Instant,
) -> Result<PayInvoiceResponse, NwcError> {
    let wait_deadline = received + PAY_INVOICE_WAIT;
    let invoice = req.invoice;
    let id = PaymentId::Lightning(invoice.payment_hash());

    // We take an `amount` only for amountless invoices, but some clients also
    // send an invoice's own amount.
    let req_amount = req.amount_msat.map(Amount::from_msat);
    let fallback_amount = match (invoice.amount(), req_amount) {
        (Some(amount), Some(req_amount)) if amount != req_amount =>
            return Err(NwcError::other("`amount` doesn't match the invoice")),
        (Some(_), _) => None,
        (None, Some(req_amount)) => Some(req_amount),
        (None, None) =>
            return Err(NwcError::other("Amountless invoice needs an `amount`")),
    };

    // Replays find the existing payment, so they wait for its outcome rather
    // than paying again.
    let pay_req = PayInvoiceRequestInner {
        invoice,
        fallback_amount,
        lud12_comment: None,
        personal_note: None,
        kind: PaymentKind::Invoice,
        partner_pk: None,
        partner_prop_fee: None,
        partner_base_fee: None,
        metadata: req.metadata,
        wait_timeout: Some(
            wait_deadline.saturating_duration_since(Instant::now()),
        ),
    };
    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = PayInvoiceCaller::UserNode {
        lsp_node_pk: &state.lsp_info.node_pk,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
        user_pk: &state.user_pk,
    };
    let ldk_route = None;
    let client_pk = Some(client.client_pk());
    lexe_ln::command::pay_invoice(
        pay_req,
        caller,
        ldk_route,
        &state.router,
        &state.channel_manager,
        &state.payments_manager,
        &state.network_graph,
        &state.chain_monitor,
        state.lsp_info.lsp_fees(),
        client_pk,
    )
    .await
    .map_err(|err| {
        if err.chain().any(|cause| cause.is::<BudgetExceeded>()) {
            NwcError::quota_exceeded(err)
        } else if err.chain().any(|cause| cause.is::<InsufficientBalance>()) {
            NwcError::insufficient_balance(err)
        } else {
            NwcError::payment_failed(err)
        }
    })?;

    // Bound the read too, so we respond before the handler times out
    let still_pending =
        || NwcError::other("Payment still pending; check `lookup_invoice`");
    let read = state.payments_manager.get_payment(&id);
    let pwm =
        tokio::time::timeout_at(wait_deadline + PAYMENT_READ_TIMEOUT, read)
            .await
            .map_err(|_| still_pending())?
            .map_err(NwcError::internal)?
            .ok_or_else(|| NwcError::internal("Payment not found"))?;
    match pwm.payment.status() {
        PaymentStatus::Pending => return Err(still_pending()),
        PaymentStatus::Completed => (),
        PaymentStatus::Failed => {
            // A retry can fail the payment for exceeding the budget
            let failure = match &pwm.payment {
                PaymentV2::OutboundInvoice(oip) => oip.failure,
                _ => None,
            };
            return Err(match failure {
                Some(failure @ LxOutboundPaymentFailure::BudgetExceeded) =>
                    NwcError::quota_exceeded(failure.as_str()),
                _ => NwcError::payment_failed(pwm.payment.status_str()),
            });
        }
    }

    let preimage = pwm.payment.preimage().ok_or_else(|| {
        NwcError::internal("Completed payment has no preimage")
    })?;
    Ok(PayInvoiceResponse {
        preimage,
        fees_paid_msat: pwm.payment.fee().msat(),
    })
}

async fn make_invoice(
    state: &RouterState,
    client: &NwcClient,
    req: MakeInvoiceRequest,
) -> Result<NwcTransaction, NwcError> {
    // NIP-47 requires an `amount`, so `0` requests an amountless invoice.
    let amount =
        (req.amount_msat != 0).then(|| Amount::from_msat(req.amount_msat));

    let expiry_secs = req.expiry_secs.unwrap_or(3600);

    // BOLT11 invoices commit to either a description or its hash, but some
    // clients (e.g. LNbits) send both. Prefer the hash, which LNURL-pay and
    // zap payers verify. Its description is then e.g. LNURL metadata or a zap
    // request, which isn't worth keeping.
    let description = match req.description_hash {
        Some(_) => None,
        None => req.description,
    };

    let create_inv_req = CreateInvoiceRequest {
        expiration_secs: expiry_secs,
        amount,
        description,
        description_hash: req.description_hash.map(|h| h.to_array()),
        lud12_comment: None,
        personal_note: None,
        kind: PaymentKind::Invoice,
        partner_pk: None,
        partner_prop_fee: None,
        partner_base_fee: None,
        metadata: req.metadata.clone(),
    };

    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = CreateInvoiceCaller::UserNode {
        lsp_info: &state.lsp_info,
        intercept_scids: &state.intercept_scids,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
    };

    let client_pk = Some(client.client_pk());
    let response = lexe_ln::command::create_invoice(
        create_inv_req,
        &state.user_pk,
        &state.channel_manager,
        &state.keys_manager,
        &state.payments_manager,
        caller,
        state.network,
        client_pk,
    )
    .await
    .map_err(NwcError::internal)?;

    let invoice = response.invoice;
    Ok(NwcTransaction {
        transaction_type: NwcTransactionType::Incoming,
        state: NwcTransactionState::Pending,
        description: invoice.description_str().map(str::to_owned),
        description_hash: invoice.description_hash(),
        preimage: None,
        payment_hash: invoice.payment_hash(),
        amount_msat: req.amount_msat,
        fees_paid_msat: 0,
        created_at_secs: invoice.saturating_created_at().to_secs(),
        expires_at_secs: Some(invoice.saturating_expires_at().to_secs()),
        settled_at_secs: None,
        invoice: Some(invoice),
        metadata: req.metadata,
    })
}

async fn lookup_invoice(
    state: &RouterState,
    req: LookupInvoiceRequest,
) -> Result<NwcTransaction, NwcError> {
    let payment_hash = req
        .payment_hash
        .or(req.invoice.as_ref().map(Invoice::payment_hash))
        .ok_or_else(|| {
            NwcError::other("Missing `payment_hash` or `invoice`")
        })?;

    // Lightning payments, incoming or outgoing, are keyed by payment hash
    let id = PaymentId::Lightning(payment_hash);
    let pwm = state
        .payments_manager
        .get_payment(&id)
        .await
        .map_err(NwcError::internal)?
        .ok_or_else(|| NwcError::not_found("Invoice not found"))?;
    nwc::into_nwc_transaction(pwm)
        .ok_or_else(|| NwcError::internal("Not a Lightning payment"))
}

async fn list_transactions(
    state: &RouterState,
    req: ListTransactionsRequest,
) -> Result<ListTransactionsResponse, NwcError> {
    // Some clients send `0` for an unset `limit` or `until`
    let limit = req.limit.filter(|&limit| limit != 0);
    let until_secs = req.until_secs.filter(|&secs| secs != 0);

    let to_timestamp =
        |secs| TimestampMs::from_secs(secs).map_err(NwcError::other);
    let created_from = req.from_secs.map(to_timestamp).transpose()?;
    // `until` is inclusive, so include all of its second
    let created_until = until_secs
        .map(to_timestamp)
        .transpose()?
        .map(|until| until.saturating_add(Duration::from_millis(999)));

    let direction = req.transaction_type.map(|tx_type| match tx_type {
        NwcTransactionType::Incoming => PaymentDirection::Inbound,
        NwcTransactionType::Outgoing => PaymentDirection::Outbound,
    });
    // Without `unpaid`, list only settled transactions
    let status = (!req.unpaid).then_some(PaymentStatus::Completed);

    let max = LIST_TRANSACTIONS_MAX_LIMIT;
    let limit =
        limit.map_or(max, |limit| u16::try_from(limit).unwrap_or(max).min(max));

    let nwc_req = NwcListPayments {
        created_from,
        created_until,
        direction,
        status,
        offset: req.offset.unwrap_or(0),
        limit,
    };
    let (pwms, total_count) = state
        .persister
        .read_nwc_payments(&nwc_req)
        .await
        .map_err(NwcError::internal)?;
    // Skipping a payment would make `total_count` overcount, so the backend
    // only lists payments NWC can represent
    let transactions = pwms
        .into_iter()
        .map(|pwm| {
            let id = pwm.payment.id();
            nwc::into_nwc_transaction(pwm).ok_or_else(|| {
                NwcError::internal(format!("Payment {id} isn't a transaction"))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ListTransactionsResponse {
        transactions,
        total_count,
    })
}
