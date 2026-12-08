use std::{
    cell::Cell,
    collections::HashMap,
    future::Future,
    num::NonZeroU64,
    pin::Pin,
    sync::{Arc, Mutex},
};

use bitcoin::secp256k1::PublicKey;
use lexe_api::types::payments::ClientPaymentId;
use lexe_common::{
    api::user::NodePk,
    constants::timeout::offers_handler::FETCH_INVOICE_TIMEOUT,
    ln::amount::Amount, secp256k1_ctx::SECP256K1,
};
use lexe_crypto::rng::{Crng, RngExt};
use lexe_tokio::notify;
use lightning::{
    blinded_path::{
        IntroductionNode, NodeIdLookUp,
        message::{MessageContext, OffersContext},
        payment::BlindedPaymentPath,
    },
    ln::channelmanager::PaymentId,
    offers::{
        invoice::Bolt12Invoice, invoice_request::InvoiceRequest, nonce::Nonce,
        offer::Offer, parse::Bolt12SemanticError,
    },
    onion_message::{
        messenger::{
            Destination, MessageSendInstructions, Responder,
            ResponseInstruction,
        },
        offers::{OffersMessage, OffersMessageHandler},
    },
    sign::NodeSigner,
};
use tokio::sync::oneshot;
use tracing::{debug, warn};

use crate::keys_manager::LexeKeysManager;

/// Async closure that resolves a user's intercept SCID to their node, if
/// they're live.
pub type InterceptScidLookupFn = dyn Fn(
        u64,
    )
        -> Pin<Box<dyn Future<Output = anyhow::Result<Option<NodePk>>> + Send>>
    + Send
    + Sync;

/// Lexe's [`OffersMessageHandler`]. Fetches BOLT12 invoices for outbound offer
/// payments, preps blinded paths for routing LSP->Usernode offer payments, and
/// passes all other offer-related messages to `inner` (the channel manager).
pub struct OffersHandler<OMH> {
    /// The `ChannelManager`
    inner: OMH,
    /// The LSP's lookup fn for user intercept SCID -> user NodePk.
    intercept_scid_lookup: Option<Arc<InterceptScidLookupFn>>,
    keys_manager: Arc<LexeKeysManager>,
    network: bitcoin::Network,
    /// Wakes the peer manager so it sends our queued requests.
    process_events_tx: notify::Sender,
    state: Mutex<FetchState>,
}

struct FetchState {
    /// Fetches awaiting a reply, keyed by the id in their reply paths.
    waiters: HashMap<FetchId, Waiter>,
    /// Invoice requests not yet handed to the onion messenger.
    outbox: Vec<(FetchId, OffersMessage, MessageSendInstructions)>,
}

struct Waiter {
    cid: ClientPaymentId,
    payer_signing_pubkey: bitcoin::secp256k1::PublicKey,
    tx: oneshot::Sender<Result<Bolt12Invoice, FetchInvoiceError>>,
}

/// Random `payment_id` placed in a fetch's reply context.
///
/// Late replies to finished fetches fall through to the channel manager, which
/// would abandon a real payment on an `InvoiceError` if the reply carried its
/// `cid`, so each fetch uses a random id instead.
#[derive(Copy, Clone, Debug, Eq, Hash, PartialEq)]
struct FetchId([u8; 32]);

#[derive(Debug, thiserror::Error)]
pub enum FetchInvoiceError {
    #[error("Couldn't build the invoice request: {0:?}")]
    Request(Bolt12SemanticError),
    /// Includes requests that failed to send and unreachable payees.
    #[error("Timed out waiting for the payee's invoice")]
    Timeout,
    #[error("Payee rejected the invoice request: {0}")]
    Rejected(String),
    #[error("Static invoices are not supported")]
    StaticInvoiceUnsupported,
}

impl<OMH> OffersHandler<OMH> {
    /// The most invoice requests a fetch sends, one per offer path. LDK's
    /// limit.
    const MAX_REQUESTS_PER_FETCH: usize = 10;

    pub fn new(
        inner: OMH,
        intercept_scid_lookup: Option<Arc<InterceptScidLookupFn>>,
        keys_manager: Arc<LexeKeysManager>,
        network: bitcoin::Network,
        process_events_tx: notify::Sender,
    ) -> Self {
        let state = FetchState {
            waiters: HashMap::new(),
            outbox: Vec::new(),
        };
        Self {
            inner,
            intercept_scid_lookup,
            keys_manager,
            network,
            process_events_tx,
            state: Mutex::new(state),
        }
    }

    /// Requests an invoice for `offer` and waits for the payee's reply,
    /// without creating LDK payment state.
    ///
    /// Signs the request under `PaymentId(cid)` so the invoice's payer
    /// metadata commits to `cid`, which paying the invoice and building payer
    /// proofs rely on.
    pub async fn fetch_invoice(
        &self,
        rng: &mut impl Crng,
        offer: &Offer,
        amount: Amount,
        quantity: Option<NonZeroU64>,
        payer_note: Option<String>,
        cid: ClientPaymentId,
    ) -> Result<Bolt12Invoice, FetchInvoiceError> {
        let request = self
            .build_request(rng, offer, amount, quantity, payer_note, cid)
            .map_err(FetchInvoiceError::Request)?;

        // An offer without paths is reachable at its signing key.
        let destinations = if request.paths().is_empty() {
            let node_pk = request.issuer_signing_pubkey().ok_or(
                FetchInvoiceError::Request(
                    Bolt12SemanticError::MissingIssuerSigningPubkey,
                ),
            )?;
            vec![Destination::Node(node_pk)]
        } else {
            request
                .paths()
                .iter()
                .take(Self::MAX_REQUESTS_PER_FETCH)
                .map(|path| Destination::BlindedPath(path.clone()))
                .collect()
        };

        let fetch_id = FetchId(rng.gen_bytes());
        let context =
            MessageContext::Offers(OffersContext::OutboundPaymentForOffer {
                payment_id: PaymentId(fetch_id.0),
            });
        let (tx, rx) = oneshot::channel();
        {
            let mut state = self.state.lock().unwrap();
            let waiter = Waiter {
                cid,
                payer_signing_pubkey: request.payer_signing_pubkey(),
                tx,
            };
            state.waiters.insert(fetch_id, waiter);
            for destination in destinations {
                let message = OffersMessage::InvoiceRequest(request.clone());
                let instructions = MessageSendInstructions::WithReplyPath {
                    destination,
                    context: context.clone(),
                };
                state.outbox.push((fetch_id, message, instructions));
            }
        }
        let _guard = FetchGuard {
            state: &self.state,
            fetch_id,
        };
        self.process_events_tx.send();

        match tokio::time::timeout(FETCH_INVOICE_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            // While we wait, the sender is only dropped after sending.
            Ok(Err(_)) | Err(_) => Err(FetchInvoiceError::Timeout),
        }
    }

    /// Mirrors LDK's `OffersMessageFlow::create_invoice_request_builder`.
    fn build_request(
        &self,
        rng: &mut impl Crng,
        offer: &Offer,
        amount: Amount,
        quantity: Option<NonZeroU64>,
        payer_note: Option<String>,
        cid: ClientPaymentId,
    ) -> Result<InvoiceRequest, Bolt12SemanticError> {
        let expanded_key = self.keys_manager.get_expanded_key();
        let nonce = Nonce::try_from(&rng.gen_bytes::<{ Nonce::LENGTH }>()[..])
            .expect("Exactly Nonce::LENGTH bytes");
        let payment_id = PaymentId(cid.0);
        let mut builder = offer
            .request_invoice(&expanded_key, nonce, &SECP256K1, payment_id)?
            .chain(self.network)?;
        if let Some(quantity) = quantity {
            builder = builder.quantity(quantity.get())?;
        }
        // `amount_msats` checks against the quantity, so it comes after.
        builder = builder.amount_msats(amount.msat())?;
        if let Some(payer_note) = payer_note {
            builder = builder.payer_note(payer_note);
        }
        builder.build_and_sign()
    }

    /// Whether `invoice` answers a [`Self::fetch_invoice`] request for `cid`
    /// on our network.
    pub fn is_requested_invoice(
        &self,
        invoice: &Bolt12Invoice,
        cid: ClientPaymentId,
    ) -> bool {
        let expanded_key = self.keys_manager.get_expanded_key();
        let verified_id =
            invoice.verify_using_metadata(&expanded_key, &SECP256K1);
        // The same keys request invoices on every network, so payer metadata
        // alone doesn't pin the network.
        invoice.is_for_offer()
            && verified_id == Ok(PaymentId(cid.0))
            && invoice.chain() == self.network.chain_hash()
    }
}

impl<OMH: NodeIdLookUp> OffersHandler<OMH> {
    /// Extract a BOLT12 `invoice`'s [`BlindedPaymentPath`]s, with special
    /// handling so that the LSP can pay offers generated by user nodes.
    ///
    /// By default the LSP can't pay user offers because it's listed as the
    /// introduction node in the blinded paths. To get around this, if we're
    /// the intro node, this "advances" those blinded paths past us (the LSP)
    /// and to the next node (presumably the user node).
    ///
    /// Mirrors LDK's
    /// `OutboundPayments::send_payment_for_bolt12_invoice_internal`.
    pub async fn maybe_advance_blinded_paths(
        &self,
        invoice: &Bolt12Invoice,
    ) -> Vec<BlindedPaymentPath> {
        let our_node_id = self.keys_manager.node_pk().0;
        let mut blinded_paths = invoice.payment_paths().to_vec();

        // Early exit if not LSP (no intercept SCID lookup fn)
        let lookup_fn =
            if let Some(lookup_fn) = self.intercept_scid_lookup.as_deref() {
                lookup_fn
            } else {
                return blinded_paths;
            };

        for path in &mut blinded_paths {
            let intro_node_id = match path.introduction_node() {
                IntroductionNode::NodeId(node_id) => *node_id,
                IntroductionNode::DirectedShortChannelId(direction, scid) =>
                    match self.inner.next_node_id(*scid) {
                        Some(next_node_id) => *direction
                            .select_pubkey(&our_node_id, &next_node_id),
                        None => continue,
                    },
            };
            if intro_node_id == our_node_id {
                helpers::advance_path(
                    &self.inner,
                    &self.keys_manager,
                    lookup_fn,
                    path,
                )
                .await;
            }
        }
        blinded_paths
    }
}

impl<OMH: OffersMessageHandler> OffersMessageHandler for OffersHandler<OMH> {
    fn handle_message(
        &self,
        message: OffersMessage,
        context: Option<OffersContext>,
        responder: Option<Responder>,
    ) -> Option<(OffersMessage, ResponseInstruction)> {
        // Our own node creates and checks reply paths, so a reply's context
        // can't be forged.
        let mut state = self.state.lock().unwrap();
        let fetch_id = match &context {
            Some(OffersContext::OutboundPaymentForOffer { payment_id })
                if state.waiters.contains_key(&FetchId(payment_id.0)) =>
                FetchId(payment_id.0),
            // The channel manager tracks no payment under a `FetchId`, so it
            // ignores late replies to finished fetches.
            _ => {
                drop(state);
                return self.inner.handle_message(message, context, responder);
            }
        };

        let result = match message {
            OffersMessage::Invoice(invoice) => {
                let waiter = &state.waiters[&fetch_id];
                // Each request uses a fresh nonce, so `payer_signing_pubkey`
                // uniquely identifies this fetch.
                let is_for_request = self
                    .is_requested_invoice(&invoice, waiter.cid)
                    && invoice.payer_signing_pubkey()
                        == waiter.payer_signing_pubkey;
                if !is_for_request {
                    warn!("Dropping an invoice that isn't for our request");
                    return None;
                }
                Ok(invoice)
            }
            OffersMessage::InvoiceError(error) =>
                Err(FetchInvoiceError::Rejected(error.to_string())),
            OffersMessage::StaticInvoice(_) =>
                Err(FetchInvoiceError::StaticInvoiceUnsupported),
            OffersMessage::InvoiceRequest(_) => {
                debug!("Ignoring an invoice request sent to a fetch's path");
                return None;
            }
        };

        let waiter = state.waiters.remove(&fetch_id).expect("Checked above");
        let _ = waiter.tx.send(result);
        None
    }

    fn release_pending_messages(
        &self,
    ) -> Vec<(OffersMessage, MessageSendInstructions)> {
        let mut messages = self
            .state
            .lock()
            .unwrap()
            .outbox
            .drain(..)
            .map(|(_, message, instructions)| (message, instructions))
            .collect::<Vec<_>>();
        messages.extend(self.inner.release_pending_messages());
        messages
    }
}

/// Removes a fetch's waiter and unsent requests when the fetch ends, including
/// when it's canceled.
struct FetchGuard<'a> {
    state: &'a Mutex<FetchState>,
    fetch_id: FetchId,
}

impl Drop for FetchGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.waiters.remove(&self.fetch_id);
        state.outbox.retain(|(id, ..)| *id != self.fetch_id);
    }
}

mod helpers {
    use super::*;

    /// Advances `path` past our node (the LSP), resolving the next hop's SCID
    /// with the channel manager, or else as a user's intercept SCID.
    ///
    /// [`BlindedPaymentPath::advance_path_by_one`] reads the SCID from our
    /// hop's encrypted payload and resolves it with a sync [`NodeIdLookUp`],
    /// but a user intercept SCID needs an async lookup. So the first attempt
    /// records the SCID, and the second answers it.
    ///
    /// NOTE(phlip9): adding a method to our LDK fork that exposes the SCID
    /// (like `decrypt_intro_payload`) could replace the first attempt.
    pub(super) async fn advance_path<OMH: NodeIdLookUp>(
        inner: &OMH,
        keys_manager: &LexeKeysManager,
        lookup: &InterceptScidLookupFn,
        path: &mut BlindedPaymentPath,
    ) {
        let scid = {
            let recorder = RecordingLookUp {
                inner,
                scid: Cell::new(None),
            };
            let advanced =
                path.advance_path_by_one(keys_manager, &recorder, &SECP256K1);
            if advanced.is_ok() {
                return;
            }
            recorder.scid.get()
        };

        let Some(scid) = scid else {
            return;
        };

        let node_pk = match lookup(scid).await {
            Ok(Some(node_pk)) => node_pk,
            Ok(None) => return,
            Err(e) => {
                warn!(%scid, "Couldn't look up intercept SCID: {e:#}");
                return;
            }
        };
        let resolved = ResolvedLookUp { scid, node_pk };
        let _ = path.advance_path_by_one(keys_manager, &resolved, &SECP256K1);
    }

    /// Answers with `inner`, recording the SCID it was asked about.
    struct RecordingLookUp<'a, L> {
        inner: &'a L,
        scid: Cell<Option<u64>>,
    }

    impl<L: NodeIdLookUp> NodeIdLookUp for RecordingLookUp<'_, L> {
        fn next_node_id(&self, scid: u64) -> Option<PublicKey> {
            self.scid.set(Some(scid));
            self.inner.next_node_id(scid)
        }
    }

    /// Answers only for `scid`.
    struct ResolvedLookUp {
        scid: u64,
        node_pk: NodePk,
    }

    impl NodeIdLookUp for ResolvedLookUp {
        fn next_node_id(&self, scid: u64) -> Option<PublicKey> {
            (scid == self.scid).then_some(self.node_pk.0)
        }
    }
}

#[cfg(test)]
mod test {
    use std::{pin::pin, time::Duration};

    use bitcoin::secp256k1::{Keypair, SecretKey};
    use futures::FutureExt;
    use lexe_common::{
        ln::network::Network, rng::FastRngDerefHack, root_seed::RootSeed,
    };
    use lexe_crypto::rng::FastRng;
    use lightning::{
        blinded_path::{
            BlindedHop,
            payment::{BlindedPayInfo, BlindedPaymentPath},
        },
        offers::{
            invoice::UnsignedBolt12Invoice, invoice_error::InvoiceError,
            offer::OfferBuilder,
        },
        types::{features::BlindedHopFeatures, payment::PaymentHash},
    };

    use super::*;
    use crate::wallet::OnchainWallet;

    const CID: ClientPaymentId = ClientPaymentId([7; 32]);

    /// A fetch takes only the invoice for its own request, and other messages
    /// pass through to the channel manager.
    #[tokio::test(start_paused = true)]
    async fn fetch_invoice_takes_its_invoice() {
        let h = Harness::new();

        // Another request under the same `cid`, as from an earlier preflight.
        let other_request = h.request(&h.offer, bitcoin::Network::Bitcoin);
        let other_invoice = h.respond(&other_request);
        let mut context = None;
        let result = h
            .fetch(|request, reply_context| {
                context = Some(reply_context);
                vec![
                    OffersMessage::Invoice(other_invoice.clone()),
                    OffersMessage::Invoice(h.respond(request)),
                ]
            })
            .await;
        let invoice = result.unwrap();
        assert_ne!(
            invoice.payer_signing_pubkey(),
            other_invoice.payer_signing_pubkey(),
        );
        assert!(h.inner_messages().is_empty());

        // The reply context hides the `cid`.
        let context = context.unwrap();
        let OffersContext::OutboundPaymentForOffer { payment_id } = context
        else {
            panic!("Unexpected reply context");
        };
        assert_ne!(payment_id.0, CID.0);

        // A late reply goes to the channel manager.
        let late = OffersMessage::InvoiceError(InvoiceError::from_string(
            "late".to_owned(),
        ));
        h.handler.handle_message(late, Some(context), None);
        assert_eq!(h.inner_messages().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_invoice_rejected() {
        let h = Harness::new();
        let result = h
            .fetch(|_, _| {
                let error = InvoiceError::from_string("no".to_owned());
                vec![OffersMessage::InvoiceError(error)]
            })
            .await;
        assert!(matches!(result, Err(FetchInvoiceError::Rejected(_))));
    }

    #[test]
    fn is_requested_invoice() {
        let h = Harness::new();
        let request = h.request(&h.offer, bitcoin::Network::Bitcoin);
        let invoice = h.respond(&request);
        assert!(h.handler.is_requested_invoice(&invoice, CID));
        let other_cid = ClientPaymentId([8; 32]);
        assert!(!h.handler.is_requested_invoice(&invoice, other_cid));

        // Requested by the same keys, but on another network.
        let testnet_offer = OfferBuilder::new(h.payee.public_key())
            .chain(bitcoin::Network::Testnet)
            .amount_msats(1_000)
            .build()
            .unwrap();
        let request = h.request(&testnet_offer, bitcoin::Network::Testnet);
        let testnet_invoice = h.respond(&request);
        assert!(!h.handler.is_requested_invoice(&testnet_invoice, CID));
    }

    #[tokio::test]
    async fn canceled_fetch_cleans_up() {
        let h = Harness::new();
        let mut rng = FastRng::from_u64(20261204);
        let fetch = h.handler.fetch_invoice(
            &mut rng,
            &h.offer,
            Amount::from_msat(1_000),
            None,
            None,
            CID,
        );
        assert!(fetch.now_or_never().is_none());

        assert!(h.handler.release_pending_messages().is_empty());
        assert!(h.handler.state.lock().unwrap().waiters.is_empty());
    }

    struct Harness {
        handler: OffersHandler<RecordingHandler>,
        keys_manager: Arc<LexeKeysManager>,
        payee: Keypair,
        offer: Offer,
        process_events_rx: Mutex<notify::Receiver>,
    }

    impl Harness {
        fn new() -> Self {
            let mut rng = FastRng::from_u64(20261203);
            let root_seed = RootSeed::from_rng(&mut rng);
            let master_xprv =
                root_seed.derive_bip32_master_xprv(Network::Regtest);
            let (wallet, _) = OnchainWallet::dummy(master_xprv, None);
            let keys_manager = Arc::new(
                LexeKeysManager::new(&mut rng, &root_seed, wallet).unwrap(),
            );
            let (process_events_tx, process_events_rx) = notify::channel();
            let handler = OffersHandler::new(
                RecordingHandler(Mutex::new(Vec::new())),
                None,
                keys_manager.clone(),
                bitcoin::Network::Bitcoin,
                process_events_tx,
            );

            let payee_sk = SecretKey::from_slice(&[0x42; 32]).unwrap();
            let payee = Keypair::from_secret_key(&SECP256K1, &payee_sk);
            let offer = OfferBuilder::new(payee.public_key())
                .amount_msats(1_000)
                .build()
                .unwrap();

            Self {
                handler,
                keys_manager,
                payee,
                offer,
                process_events_rx: Mutex::new(process_events_rx),
            }
        }

        /// Fetches an invoice for [`CID`], answering the fetch's request with
        /// the messages `reply` returns. Times out unless they end the fetch.
        async fn fetch(
            &self,
            reply: impl FnOnce(&InvoiceRequest, OffersContext) -> Vec<OffersMessage>,
        ) -> Result<Bolt12Invoice, FetchInvoiceError> {
            let mut rng = FastRng::from_u64(20261204);
            let mut fetch = pin!(self.handler.fetch_invoice(
                &mut rng,
                &self.offer,
                Amount::from_msat(1_000),
                None,
                None,
                CID,
            ));
            assert!(futures::poll!(&mut fetch).is_pending());

            // The fetch queued its request and woke the peer manager.
            assert!(self.process_events_rx.lock().unwrap().try_recv());
            let mut sent = self.handler.release_pending_messages();
            let (message, instructions) = sent.pop().unwrap();
            assert!(sent.is_empty());
            let OffersMessage::InvoiceRequest(request) = message else {
                panic!("Expected an invoice request");
            };
            let MessageSendInstructions::WithReplyPath {
                context: MessageContext::Offers(context),
                ..
            } = instructions
            else {
                panic!("Expected an offers reply path");
            };

            for message in reply(&request, context.clone()) {
                self.handler.handle_message(
                    message,
                    Some(context.clone()),
                    None,
                );
            }
            fetch.await
        }

        /// Builds an invoice request for [`CID`] on `network`.
        fn request(
            &self,
            offer: &Offer,
            network: bitcoin::Network,
        ) -> InvoiceRequest {
            let expanded_key = self.keys_manager.get_expanded_key();
            let nonce =
                Nonce::from_entropy_source(FastRngDerefHack::from_u64(1));
            offer
                .request_invoice(
                    &expanded_key,
                    nonce,
                    &SECP256K1,
                    PaymentId(CID.0),
                )
                .unwrap()
                .chain(network)
                .unwrap()
                .amount_msats(1_000)
                .unwrap()
                .build_and_sign()
                .unwrap()
        }

        fn respond(&self, request: &InvoiceRequest) -> Bolt12Invoice {
            let path = BlindedPaymentPath::from_blinded_path_and_payinfo(
                self.payee.public_key(),
                self.payee.public_key(),
                vec![BlindedHop {
                    blinded_node_id: self.payee.public_key(),
                    encrypted_payload: Vec::new(),
                }],
                BlindedPayInfo {
                    fee_base_msat: 0,
                    fee_proportional_millionths: 0,
                    cltv_expiry_delta: 0,
                    htlc_minimum_msat: 0,
                    htlc_maximum_msat: u64::MAX,
                    features: BlindedHopFeatures::empty(),
                },
            );
            let created_at = Duration::from_secs(1_700_000_000);
            request
                .respond_with_no_std(
                    vec![path],
                    PaymentHash([1; 32]),
                    created_at,
                )
                .unwrap()
                .build()
                .unwrap()
                .sign(|invoice: &UnsignedBolt12Invoice| {
                    let digest = invoice.as_ref().as_digest();
                    Ok(SECP256K1.sign_schnorr_no_aux_rand(digest, &self.payee))
                })
                .unwrap()
        }

        fn inner_messages(&self) -> Vec<OffersMessage> {
            self.handler.inner.0.lock().unwrap().clone()
        }
    }

    struct RecordingHandler(Mutex<Vec<OffersMessage>>);

    impl OffersMessageHandler for RecordingHandler {
        fn handle_message(
            &self,
            message: OffersMessage,
            _context: Option<OffersContext>,
            _responder: Option<Responder>,
        ) -> Option<(OffersMessage, ResponseInstruction)> {
            self.0.lock().unwrap().push(message);
            None
        }
    }
}
