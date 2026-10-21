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

use lexe_api::{
    models::{
        command::CreateInvoiceRequest,
        nwc::nip47::{
            GetInfoResponse, MakeInvoiceRequest, MakeInvoiceResponse, NwcError,
            NwcMethod, NwcRequestPayload, NwcResponsePayload,
            NwcTransactionType,
        },
    },
    types::{Empty, payments::PaymentKind},
};
use lexe_byte_array::ByteArray;
use lexe_common::ln::{amount::Amount, network::Network};
use lexe_ln::command::CreateInvoiceCaller;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    nwc::{self, NwcClient},
    server::RouterState,
};

/// `LxColors.moneyGoUp`
const NODE_COLOR: &str = "14b87d";

/// Handle a `client`'s NWC request by routing to the appropriate command
/// handler, if the client was granted the method. Returns the serialized
/// [`NwcResponsePayload`].
pub(super) async fn handle_nwc_request(
    state: &RouterState,
    client: &NwcClient,
    req: &NwcRequestPayload<'_>,
) -> String {
    let method = &req.method;
    let not_implemented = || {
        let error = NwcError::not_implemented("Method not implemented");
        error_json(method, error)
    };

    // Unsupported methods are never granted, so report them as unimplemented
    // rather than restricted
    if nwc::required_permission(method).is_none() {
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
        NwcMethod::MakeInvoice => call(req, |p| make_invoice(state, p)).await,
        _ => not_implemented(),
    }
}

/// Call one NWC method. Parse the params, run `f`, return the serialized
/// [`NwcResponsePayload<R>`] as a string.
async fn call<'a, P, R, F, Fut>(req: &NwcRequestPayload<'a>, f: F) -> String
where
    P: Deserialize<'a>,
    R: Serialize,
    F: FnOnce(P) -> Fut,
    Fut: Future<Output = anyhow::Result<R>>,
{
    let method = &req.method;
    let result = match req.params::<P>() {
        Ok(params) => f(params).await.map_err(NwcError::internal),
        Err(err) =>
            Err(NwcError::other(format!("Invalid {method} params: {err}"))),
    };
    response_json(method, result)
}

/// Serialize the error [`NwcResponsePayload`] to a `method` request.
pub(super) fn error_json(method: &NwcMethod, error: NwcError) -> String {
    response_json::<()>(method, Err(error))
}

/// Serialize the [`NwcResponsePayload`] to a `method` request.
fn response_json<R: Serialize>(
    method: &NwcMethod,
    result: Result<R, NwcError>,
) -> String {
    let (result, error) = match result {
        Ok(result) => (Some(result), None),
        Err(error) => {
            warn!("NWC {method} request failed: {error:?}");
            (None, Some(error))
        }
    };
    let payload = NwcResponsePayload {
        result_type: method.clone(),
        result,
        error,
    };
    serde_json::to_string(&payload)
        .expect("NwcResponsePayload serialization cannot fail")
}

async fn get_info(
    state: &RouterState,
    client: &NwcClient,
    _: Empty,
) -> anyhow::Result<GetInfoResponse> {
    let best_block = state.channel_manager.current_best_block();

    // NIP-47 only supports mainnet, regtest, testnet, and signet.
    let network = match state.network {
        Network::Mainnet => "mainnet",
        Network::Regtest => "regtest",
        Network::Testnet4 => "testnet",
        Network::Testnet3 => "testnet",
        Network::Signet => "signet",
    };

    Ok(GetInfoResponse {
        alias: format!("lexe-{}", state.user_pk.short()),
        color: NODE_COLOR.to_owned(),
        pubkey: state.node_pk,
        network: network.to_string(),
        block_height: best_block.height,
        block_hash: best_block.block_hash,
        methods: client.methods().iter().cloned().collect(),
    })
}

async fn make_invoice(
    state: &RouterState,
    req: MakeInvoiceRequest,
) -> anyhow::Result<MakeInvoiceResponse> {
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
    };

    let user_exists_fn = state.user_cache.user_exists_fn();
    let caller = CreateInvoiceCaller::UserNode {
        lsp_info: &state.lsp_info,
        intercept_scids: &state.intercept_scids,
        user_exists_fn: &user_exists_fn,
        partners: &state.partners,
    };

    // TODO(nicole): Record the NWC client once `PaymentMetadata` has a field
    // for it; `client_pk` is for SDK clients only.
    let client_pk = None;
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
    .await?;

    let invoice = response.invoice;
    Ok(MakeInvoiceResponse {
        transaction_type: NwcTransactionType::Incoming,
        description: invoice.description_str().map(str::to_owned),
        description_hash: invoice.description_hash(),
        payment_hash: invoice.payment_hash(),
        amount_msat: req.amount_msat,
        fees_paid_msat: 0,
        created_at_secs: invoice.saturating_created_at().to_secs(),
        expires_at_secs: invoice.saturating_expires_at().to_secs(),
        invoice,
    })
}
