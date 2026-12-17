//! # API Definitions
//!
//! This module, as closely as possible, defines the various APIs exposed by
//! different services to different clients. Although we do not have
//! compile-time guarantees that the services exposed exactly match the
//! definitions below, it is straightforward to compare the Axum routers and
//! handlers with the definitions below to ensure consistency.
//!
//! ## Guidelines
//!
//! All API requests and responses should return structs for upgradeability,
//! e.g. [`UserPkStruct`] instead of [`UserPk`].
//!
//! If an API method takes or returns nothing, make the type [`Empty`] and NOT
//! `()` (unit type). Using `()` makes it impossible to add optional fields in a
//! backwards-compatible way.
//!
//! Each endpoint should be documented with:
//! - 1) HTTP method e.g. `GET`
//! - 2) Endpoint e.g. `/user/v2/node_info`
//! - 3) Data used to make the request e.g. `Empty`
//! - 4) The return type e.g. `NodeInfo`
//!
//! The methods below should resemble the data actually sent across the wire.
//!
//! [`Empty`]: crate::types::Empty
//! [`UserPk`]: lexe_common::api::user::UserPk
//! [`UserPkStruct`]: lexe_common::api::user::UserPkStruct

#![deny(missing_docs)]
// We don't export our traits currently so auto trait stability is not relevant.
#![allow(async_fn_in_trait)]

use std::collections::HashSet;

use async_trait::async_trait;
use bytes::Bytes;
use lexe_common::api::{
    MegaId,
    auth::{
        BearerAuthRequestWire, BearerAuthResponse, BearerAuthToken,
        UserSignupRequestWire, UserSignupRequestWireV1,
    },
    fiat_rates::FiatRates,
    models::{SignMsgRequest, SignMsgResponse, Status},
    provision::NodeProvisionRequest,
    test_event::TestEventOp,
    user::{GetNewScidsRequest, MaybeUser, Scids, UserPk},
    version::{CurrentEnclaves, EnclavesToProvision, NodeEnclave},
};
#[cfg(doc)]
use lexe_common::{
    api::MegaIdStruct,
    api::models::BroadcastedTxInfo,
    api::user::NodePkStruct,
    api::user::{UserPkSet, UserPkStruct},
    api::version::MeasurementStruct,
};
use lexe_crypto::ed25519;
use lexe_enclave::enclave::Measurement;
use lightning::events::Event;

#[cfg(doc)]
use crate::types::payments::{PaymentCreatedIndex, PaymentId};
use crate::{
    error::{
        BackendApiError, GatewayApiError, LspApiError, MegaApiError,
        NodeApiError, RelayApiError, RunnerApiError,
    },
    models::{
        command::{
            BackupInfo, CancelPaymentRequest, CheckAddressRequest,
            CheckAddressResponse, CloseChannelPreflightRequest,
            CloseChannelPreflightResponse, CloseChannelRequest,
            CreateInvoiceRequest, CreateInvoiceResponse, CreateOfferRequest,
            CreateOfferResponse, CreatePayerProofRequest,
            CreatePayerProofResponse, DebugInfo, EnclavesToProvisionRequest,
            GetExclusiveAddressResponse, GetFiatRatesRequest,
            GetGeneratedUsernameResponse, GetHumanBitcoinAddressResponse,
            GetNewPayments, GetNextUnusedAddressResponse,
            GetUpdatedPaymentMetadata, GetUpdatedPayments,
            HumanBitcoinAddressV1, LatestPaymentUpdateResponse,
            ListChannelsResponse, NodeCheckAddressRequest,
            NodeCheckAddressResponse, NodeInfo, OpenChannelPreflightRequest,
            OpenChannelPreflightResponse, OpenChannelRequest,
            OpenChannelResponse, PayInvoicePreflightRequest,
            PayInvoicePreflightResponse, PayInvoiceRequest, PayInvoiceResponse,
            PayOfferPreflightRequest, PayOfferPreflightResponse,
            PayOfferRequest, PayOfferResponse, PayOnchainPreflightRequest,
            PayOnchainPreflightResponse, PayOnchainRequest, PayOnchainResponse,
            PaymentCreatedIndexes, PaymentIdStruct, ResyncRequest, SetupGDrive,
            UpdatePersonalNote, UpdateUserSettingsRequest,
            UpsertCustomHumanBitcoinAddress,
            UpsertGeneratedHumanBitcoinAddress,
            UpsertHumanBitcoinAddressResponse, UserSettings, VecPaymentId,
        },
        lsp::GetExternalChannelsResponse,
        nwc::{
            CreateNwcClientRequest, CreateNwcClientResponse, DbNwcClient,
            DbNwcClientFields, GetNwcClients, ListNwcClientResponse,
            ListNwcClients, NostrPkStruct, NwcListPayments,
            NwcListPaymentsResponse, UpdateNwcClientRequest,
            UpdateNwcClientResponse, VecDbNwcClient,
        },
        runner::{
            MegaNodeApiUserEvictRequest, MegaNodeApiUserRunRequest,
            MegaNodeApiUserRunResponse, UserFinishedRequest,
            UserLeaseRenewalRequest,
        },
    },
    revocable_clients::models::{
        CreateRevocableClientRequest, CreateRevocableClientResponse,
        GetClientInfoResponse, ListRevocableClients,
        ListRevocableClientsResponse, UpdateClientResponse,
        UpdateClientWithBudgetRequest,
    },
    types::{
        Empty,
        lnurl::{
            LnurlCallbackRequest, LnurlCallbackResponse, LnurlError,
            LnurlPayRequestWire, LnurlVerifyResponse,
        },
        payments::{
            DbPaymentMetadata, DbPaymentV2, MaybeBasicPaymentV2,
            MaybeDbPaymentMetadata, MaybeDbPaymentV2,
            UpsertPaymentWithMetadataBatchRequest,
            UpsertPaymentWithMetadataRequest, VecBasicPaymentV1,
            VecBasicPaymentV2, VecDbPaymentMetadata, VecDbPaymentV1,
            VecDbPaymentV2,
        },
        ports::MegaPorts,
        sealed_seed::{MaybeSealedSeed, SealedSeed, SealedSeedId},
        username::UsernameStruct,
    },
    vfs::{
        UpsertOrDeleteFileBatchRequest, VfsDirectory, VfsDirectoryList,
        VfsFileId,
    },
};

// TODO(max): To make clear that only upgradeable structs are being serialized,
// these methods should take e.g. `&UserPkStruct` instead of `UserPk`.

/// Defines the api that the backend exposes to the user (via the gateway).
pub trait UserBackendApi {
    /// POST /user/v2/signup [`ed25519::Signed<UserSignupRequestWire>`]
    ///                   -> [`Empty`]
    async fn signup_v2(
        &self,
        signed_req: &ed25519::Signed<&UserSignupRequestWire>,
    ) -> Result<Empty, BackendApiError>;

    /// POST /user/v1/signup [`ed25519::Signed<UserSignupRequestWireV1>`]
    ///                   -> [`Empty`]
    // TODO(phlip9): remove once all installed mobile clients above `app-v0.7.6`
    #[deprecated = "Use the `signup_v2` API instead"]
    async fn signup_v1(
        &self,
        signed_req: &ed25519::Signed<&UserSignupRequestWireV1>,
    ) -> Result<Empty, BackendApiError>;
}

/// Defines the api that the gateway directly exposes to the user.
pub trait UserGatewayApi {
    /// GET /user/v1/fiat_rates [`Empty`] -> [`FiatRates`]
    async fn get_fiat_rates(&self) -> Result<FiatRates, GatewayApiError>;

    /// Get the index of the user's latest payment update.
    ///
    /// GET /user/v1/latest_payment_update [`Empty`]
    ///                                 -> [`LatestPaymentUpdateResponse`]
    async fn latest_payment_update(
        &self,
        auth: BearerAuthToken,
    ) -> Result<LatestPaymentUpdateResponse, GatewayApiError>;

    /// Checks an address for on-chain activity since a block height, and
    /// records any receives to it, returning their ids.
    ///
    /// POST /user/v1/check_address [`CheckAddressRequest`]
    ///                          -> [`CheckAddressResponse`]
    async fn check_address(
        &self,
        req: &CheckAddressRequest,
        auth: BearerAuthToken,
    ) -> Result<CheckAddressResponse, GatewayApiError>;

    /// Query which node enclaves the user needs to provision to.
    ///
    /// POST /user/v1/enclaves_to_provision
    /// [`EnclavesToProvisionRequest`] -> [`EnclavesToProvision`]
    async fn enclaves_to_provision(
        &self,
        req: &EnclavesToProvisionRequest,
        auth: BearerAuthToken,
    ) -> Result<EnclavesToProvision, GatewayApiError>;

    /// Get the measurement and semver version of the latest node release.
    ///
    /// GET /user/v1/latest_release [`Empty`] -> [`NodeEnclave`]
    #[deprecated(note = "since app-v0.8.1: Use current_releases() instead")]
    async fn latest_release(&self) -> Result<NodeEnclave, GatewayApiError>;

    /// Get the measurements, enclave machine id and versions of all
    /// current node enclaves.
    ///
    /// GET /user/v1/current_releases [`Empty`] -> [`CurrentEnclaves`]
    #[deprecated(note = "since app-v0.8.8: Use current_enclaves() instead")]
    async fn current_releases(
        &self,
    ) -> Result<CurrentEnclaves, GatewayApiError>;

    /// Get the measurements, enclave machine id and versions of all
    /// current node enclaves.
    ///
    /// GET /user/v1/current_enclaves [`Empty`] -> [`CurrentEnclaves`]
    async fn current_enclaves(
        &self,
    ) -> Result<CurrentEnclaves, GatewayApiError>;
}

/// Defines the api that the node exposes to the user during provisioning.
pub trait UserNodeProvisionApi {
    /// Provision a given [`NodeEnclave`]. The server's remote attestation will
    /// be checked against our expected enclave [`Measurement`].
    ///
    /// POST /user/v1/provision [`NodeProvisionRequest`] -> [`Empty`]
    async fn provision(
        &self,
        enclave: &NodeEnclave,
        data: NodeProvisionRequest,
    ) -> Result<Empty, NodeApiError>;
}

/// Defines the api that the node exposes to the user during normal operation.
pub trait UserNodeRunApi {
    /// GET /user/v2/node_info [`Empty`] -> [`NodeInfo`]
    async fn node_info(&self) -> Result<NodeInfo, NodeApiError>;

    /// GET /user/v1/debug_info [`Empty`] -> [`DebugInfo`]
    async fn debug_info(&self) -> Result<DebugInfo, NodeApiError>;

    /// GET /user/v1/list_channels [`Empty`] -> [`ListChannelsResponse`]
    async fn list_channels(&self)
    -> Result<ListChannelsResponse, NodeApiError>;

    /// GET /user/v1/settings [`Empty`] -> [`UserSettings`]
    async fn get_user_settings(&self) -> Result<UserSettings, NodeApiError>;

    /// PUT /user/v1/settings [`UpdateUserSettingsRequest`] -> [`UserSettings`]
    async fn update_user_settings(
        &self,
        req: UpdateUserSettingsRequest,
    ) -> Result<UserSettings, NodeApiError>;

    /// POST /user/v1/sign_message [`SignMsgRequest`] -> [`SignMsgResponse`]
    ///
    /// Introduced in `node-v0.6.5`.
    async fn sign_message(
        &self,
        req: SignMsgRequest,
    ) -> Result<SignMsgResponse, NodeApiError>;

    /// POST /user/v1/open_channel [`OpenChannelRequest`]
    ///                         -> [`OpenChannelResponse`]
    ///
    /// Opens a channel to the LSP.
    async fn open_channel(
        &self,
        req: OpenChannelRequest,
    ) -> Result<OpenChannelResponse, NodeApiError>;

    /// POST /user/v1/open_channel_preflight [`OpenChannelPreflightRequest`]
    ///                                   -> [`OpenChannelPreflightResponse`]
    ///
    /// Estimate on-chain fees required for an [`open_channel`] to the LSP.
    ///
    /// [`open_channel`]: UserNodeRunApi::open_channel
    async fn open_channel_preflight(
        &self,
        req: OpenChannelPreflightRequest,
    ) -> Result<OpenChannelPreflightResponse, NodeApiError>;

    /// POST /user/v1/close_channel [`CloseChannelRequest`] -> [`Empty`]
    ///
    /// Closes a channel to the LSP.
    async fn close_channel(
        &self,
        req: CloseChannelRequest,
    ) -> Result<Empty, NodeApiError>;

    /// POST /user/v1/close_channel_preflight [`CloseChannelPreflightRequest`]
    ///                                    -> [`CloseChannelPreflightResponse`]
    ///
    /// Estimate the on-chain fees required for a [`close_channel`].
    ///
    /// [`close_channel`]: UserNodeRunApi::close_channel
    async fn close_channel_preflight(
        &self,
        req: CloseChannelPreflightRequest,
    ) -> Result<CloseChannelPreflightResponse, NodeApiError>;

    /// POST /user/v1/create_invoice [`CreateInvoiceRequest`]
    ///                           -> [`CreateInvoiceResponse`]
    async fn create_invoice(
        &self,
        req: CreateInvoiceRequest,
    ) -> Result<CreateInvoiceResponse, NodeApiError>;

    /// POST /user/v1/pay_invoice [`PayInvoiceRequest`] ->
    /// [`PayInvoiceResponse`]
    async fn pay_invoice(
        &self,
        req: PayInvoiceRequest,
    ) -> Result<PayInvoiceResponse, NodeApiError>;

    /// POST /user/v1/pay_invoice_preflight [`PayInvoicePreflightRequest`]
    ///                                  -> [`PayInvoicePreflightResponse`]
    ///
    /// This endpoint lets the app ask its node to "pre-flight" a BOLT11 invoice
    /// payment without going through with the actual payment. We verify as much
    /// as we can, find a route, and get the fee estimates.
    async fn pay_invoice_preflight(
        &self,
        req: PayInvoicePreflightRequest,
    ) -> Result<PayInvoicePreflightResponse, NodeApiError>;

    /// POST /user/v1/create_offer [`CreateOfferRequest`]
    ///                         -> [`CreateOfferResponse`]
    ///
    /// Create a new Lightning offer (BOLT12).
    //
    // Added in `node-v0.7.3`.
    async fn create_offer(
        &self,
        req: CreateOfferRequest,
    ) -> Result<CreateOfferResponse, NodeApiError>;

    /// POST /user/v1/pay_offer [`PayOfferRequest`] -> [`PayOfferResponse`]
    ///
    /// Pay a Lightning offer (BOLT12).
    //
    // Added in `node-v0.7.4`.
    async fn pay_offer(
        &self,
        req: PayOfferRequest,
    ) -> Result<PayOfferResponse, NodeApiError>;

    /// POST /user/v1/pay_offer_preflight [`PayOfferPreflightRequest`]
    ///                                -> [`PayOfferPreflightResponse`]
    ///
    /// This endpoint lets the app ask its node to "pre-flight" a Lightning
    /// offer (BOLT12) payment without going through with the actual payment. We
    /// verify as much as we can, find a route, and get the fee estimates.
    //
    // Added in `node-v0.7.4`.
    async fn pay_offer_preflight(
        &self,
        req: PayOfferPreflightRequest,
    ) -> Result<PayOfferPreflightResponse, NodeApiError>;

    /// POST /user/v1/create_payer_proof [`CreatePayerProofRequest`]
    ///                               -> [`CreatePayerProofResponse`]
    ///
    /// Prove that we paid a completed outbound offer (BOLT12) payment,
    /// disclosing only the invoice fields the caller asks for.
    //
    // Added in `node-v0.10.2`.
    async fn create_payer_proof(
        &self,
        req: CreatePayerProofRequest,
    ) -> Result<CreatePayerProofResponse, NodeApiError>;

    // TODO(phlip9): BOLT12: /user/request_refund

    /// POST /user/v1/get_next_unused_address [`Empty`]
    ///                                    -> [`GetNextUnusedAddressResponse`]
    ///
    /// Returns an address which can be used to receive funds. It is unused
    /// unless there is an incoming tx and BDK hasn't detected it yet.
    async fn get_next_unused_address(
        &self,
    ) -> Result<GetNextUnusedAddressResponse, NodeApiError>;

    /// POST /user/v1/get_exclusive_address [`Empty`]
    ///                                  -> [`GetExclusiveAddressResponse`]
    ///
    /// Returns a new address which has never been issued before, to this or
    /// any other client, and never will be again, so a payment to it can be
    /// attributed to exactly one caller (e.g. a payment gateway issuing one
    /// address per invoice).
    ///
    /// The node does not watch the address for incoming payments, so they are
    /// detected only by `check_address`. Callers that only want to avoid
    /// address reuse should use `get_next_unused_address`, which is watched
    /// indefinitely.
    // Added in node-v0.10.9
    async fn get_exclusive_address(
        &self,
    ) -> Result<GetExclusiveAddressResponse, NodeApiError>;

    /// POST /user/v1/pay_onchain [`PayOnchainRequest`] ->
    /// [`PayOnchainResponse`]
    ///
    /// Pay bitcoin onchain. If the address is valid and we have sufficient
    /// onchain funds, this will broadcast a new transaction to the bitcoin
    /// mempool.
    async fn pay_onchain(
        &self,
        req: PayOnchainRequest,
    ) -> Result<PayOnchainResponse, NodeApiError>;

    /// POST /user/v1/pay_onchain_preflight [`PayOnchainPreflightRequest`]
    ///                                  -> [`PayOnchainPreflightResponse`]
    ///
    /// Returns estimated network fees for a potential onchain payment.
    async fn pay_onchain_preflight(
        &self,
        req: PayOnchainPreflightRequest,
    ) -> Result<PayOnchainPreflightResponse, NodeApiError>;

    /// GET /user/v1/payments/id [`PaymentIdStruct`] -> [`MaybeBasicPaymentV2`]
    //
    // Added in `node-v0.8.10`.
    async fn get_payment_by_id(
        &self,
        req: PaymentIdStruct,
    ) -> Result<MaybeBasicPaymentV2, NodeApiError>;

    /// POST /app/payments/indexes [`PaymentCreatedIndexes`]
    ///                         -> [`VecDbPaymentV1`]
    ///
    /// Fetch a batch of payments by their [`PaymentCreatedIndex`]s. This is
    /// typically used by a mobile client to poll for updates on payments
    /// which it currently has stored locally as "pending"; the intention is
    /// to check if any of these payments have been updated.
    //
    // We use POST because there may be a lot of idxs, which might be too large
    // to fit inside query parameters.
    #[deprecated(note = "since app-v0.8.9+29 and sdk-sidecar-v0.3.1: \
                         Use get_payments_by_ids instead")]
    async fn get_payments_by_indexes(
        &self,
        req: PaymentCreatedIndexes,
    ) -> Result<VecBasicPaymentV1, NodeApiError>;

    /// GET /app/payments/new [`GetNewPayments`] -> [`VecBasicPaymentV1`]
    #[deprecated(note = "since app-v0.8.9+29 and sdk-sidecar-v0.3.1: \
                         Use get_updated_payments instead")]
    async fn get_new_payments(
        &self,
        req: GetNewPayments,
    ) -> Result<VecBasicPaymentV1, NodeApiError>;

    /// GET /user/v1/payments/updated [`GetUpdatedPayments`]
    ///                            -> [`VecBasicPaymentV2`]
    async fn get_updated_payments(
        &self,
        req: GetUpdatedPayments,
    ) -> Result<VecBasicPaymentV2, NodeApiError>;

    /// PUT /user/v1/payments/note [`UpdatePersonalNote`] -> [`Empty`]
    async fn update_personal_note(
        &self,
        req: UpdatePersonalNote,
    ) -> Result<Empty, NodeApiError>;

    /// POST /user/v1/cancel_payment [`CancelPaymentRequest`] -> [`Empty`]
    ///
    /// Cancel an inbound invoice payment. Idempotent.
    // Added in node-v0.10.4
    async fn cancel_payment(
        &self,
        req: CancelPaymentRequest,
    ) -> Result<Empty, NodeApiError>;

    /// Get information about the client used to make this request.
    ///
    /// GET /user/v1/client_info [`Empty`] -> [`GetClientInfoResponse`]
    // Added in `node-v0.10.4`
    async fn client_info(&self) -> Result<GetClientInfoResponse, NodeApiError>;

    /// Lists all revocable clients.
    ///
    /// GET /user/v1/clients [`ListRevocableClients`]
    ///                   -> [`ListRevocableClientsResponse`]
    // Added in `node-0.7.9`
    async fn list_revocable_clients(
        &self,
        req: ListRevocableClients,
    ) -> Result<ListRevocableClientsResponse, NodeApiError>;

    /// Creates a new revocable client. Returns the newly issued client cert.
    ///
    /// POST /user/v1/clients [`CreateRevocableClientRequest`]
    ///                    -> [`CreateRevocableClientResponse`]
    // Added in `node-0.7.9`
    async fn create_revocable_client(
        &self,
        req: CreateRevocableClientRequest,
    ) -> Result<CreateRevocableClientResponse, NodeApiError>;

    /// Updates this revocable client. Returns the updated client.
    ///
    /// PUT /user/v1/clients [`UpdateClientWithBudgetRequest`]
    ///                   -> [`UpdateClientResponse`]
    // Added in `node-0.7.9`
    async fn update_revocable_client(
        &self,
        req: UpdateClientWithBudgetRequest,
    ) -> Result<UpdateClientResponse, NodeApiError>;

    /// List all broadcasted transactions.
    ///
    /// GET /user/v1/list_broadcasted_txs [`Empty`] ->
    /// [`Vec<BroadcastedTxInfo>`]
    async fn list_broadcasted_txs(
        &self,
    ) -> Result<serde_json::Value, NodeApiError>;

    /// Get the current status of Node backup.
    ///
    /// GET /user/v1/backup [`Empty`] -> [`BackupInfo`]
    async fn backup_info(&self) -> Result<BackupInfo, NodeApiError>;

    /// Setup GDrive backup.
    ///
    /// POST /user/v1/backup/gdrive [`SetupGDrive`] -> [`Empty`]
    async fn setup_gdrive(
        &self,
        req: SetupGDrive,
    ) -> Result<Empty, NodeApiError>;

    /// GET /user/v2/human_bitcoin_address [`Empty`]
    ///                                 -> [`GetHumanBitcoinAddressResponse`]
    async fn get_human_bitcoin_address(
        &self,
    ) -> Result<GetHumanBitcoinAddressResponse, NodeApiError>;

    /// GET /app/human_bitcoin_address [`Empty`] -> [`HumanBitcoinAddressV1`]
    //
    // compat: app v0.9.2+36..=v0.9.10+48 use this to fetch the user's HBA.
    // TODO(max): Remove once all apps are >= v0.9.11
    #[deprecated(note = "since app-v0.9.11+49 and sdk-sidecar-v0.4.13: \
                         Use get_human_bitcoin_address instead")]
    async fn get_human_bitcoin_address_v1(
        &self,
    ) -> Result<HumanBitcoinAddressV1, NodeApiError>;

    /// PUT /user/v2/human_bitcoin_address [`UsernameStruct`]
    ///                                 -> [`UpsertHumanBitcoinAddressResponse`]
    async fn upsert_custom_human_bitcoin_address(
        &self,
        req: UsernameStruct,
    ) -> Result<UpsertHumanBitcoinAddressResponse, NodeApiError>;

    /// GET /app/payment_address [`Empty`] -> [`HumanBitcoinAddressV1`]
    //
    // compat: app v0.8.9+28..=v0.9.1+33 use this to fetch the user's HBA.
    // TODO(max): Remove once all apps are >= v0.9.2
    #[deprecated(note = "since app-v0.9.3 and sdk-sidecar-v0.4.2: \
                         Use get_human_bitcoin_address_v1 instead")]
    async fn get_payment_address_v1(
        &self,
    ) -> Result<HumanBitcoinAddressV1, NodeApiError>;

    /// List NWC clients for the current user.
    ///
    /// GET /user/v1/nwc_clients [`ListNwcClients`]
    ///                       -> [`ListNwcClientResponse`]
    async fn list_nwc_clients(
        &self,
        req: ListNwcClients,
    ) -> Result<ListNwcClientResponse, NodeApiError>;

    /// Create an NWC client, or replace an existing client with the same
    /// `client_nostr_pk`.
    ///
    /// POST /user/v1/nwc_clients [`CreateNwcClientRequest`]
    ///                        -> [`CreateNwcClientResponse`]
    async fn create_nwc_client(
        &self,
        req: CreateNwcClientRequest,
    ) -> Result<CreateNwcClientResponse, NodeApiError>;

    /// Update an existing NWC client, e.g. to revoke it.
    ///
    /// PUT /user/v1/nwc_clients [`UpdateNwcClientRequest`]
    ///                       -> [`UpdateNwcClientResponse`]
    async fn update_nwc_client(
        &self,
        req: UpdateNwcClientRequest,
    ) -> Result<UpdateNwcClientResponse, NodeApiError>;
}

/// The bearer auth API exposed by the backend (sometimes via the gateway) to
/// various consumers. This trait is defined separately from the
/// usual `ConsumerServiceApi` traits because `BearerAuthenticator` needs to
/// abstract over a generic implementor of [`BearerAuthBackendApi`].
#[async_trait]
pub trait BearerAuthBackendApi {
    /// POST /CONSUMER/bearer_auth [`ed25519::Signed<BearerAuthRequest>`]
    ///                         -> [`BearerAuthResponse`]
    ///
    /// Valid values for `CONSUMER` are: "app", "node" and "lsp".
    async fn bearer_auth(
        &self,
        signed_req: &ed25519::Signed<&BearerAuthRequestWire>,
    ) -> Result<BearerAuthResponse, BackendApiError>;
}

/// Defines the API the mega node exposes to the Lexe operators.
///
/// NOTE: For performance, this API does not use TLS! This API should only
/// contain methods for limited operational and lifecycle management endpoints.
pub trait LexeMegaApi {
    /// POST /lexe/run_user [`MegaNodeApiUserRunRequest`]
    ///                  -> [`MegaNodeApiUserRunResponse`]
    async fn run_user(
        &self,
        req: MegaNodeApiUserRunRequest,
    ) -> Result<MegaNodeApiUserRunResponse, MegaApiError>;

    /// POST /lexe/evict_user [`MegaNodeApiUserEvictRequest`] -> [`Empty`]
    async fn evict_user(
        &self,
        req: MegaNodeApiUserEvictRequest,
    ) -> Result<Empty, MegaApiError>;

    /// GET /lexe/status [`MegaIdStruct`] -> [`Status`]
    async fn status_mega(
        &self,
        mega_id: MegaId,
    ) -> Result<Status, MegaApiError>;

    /// POST /lexe/shutdown [`Empty`] -> [`Empty`]
    async fn shutdown_mega(&self) -> Result<Empty, MegaApiError>;
}

/// Defines the API the node exposes to the Lexe operators at run time.
///
/// NOTE: For performance, this API does not use TLS! This API should only
/// contain methods for limited operational and lifecycle management endpoints.
pub trait LexeNodeRunApi {
    /// GET /lexe/status [`UserPkStruct`] -> [`Status`]
    async fn status_run(&self, user_pk: UserPk)
    -> Result<Status, NodeApiError>;

    /// POST /lexe/resync [`ResyncRequest`] -> [`Empty`]
    ///
    /// Triggers an immediate resync of BDK and LDK. Optionally full sync the
    /// BDK wallet. Returns only once sync, including onchain payment
    /// reconciliation, has either completed or timed out.
    async fn resync(&self, req: ResyncRequest) -> Result<Empty, NodeApiError>;

    /// POST /lexe/check_address [`NodeCheckAddressRequest`]
    ///                       -> [`NodeCheckAddressResponse`]
    ///
    /// Syncs the wallet along with one of its addresses, records any new
    /// receives to it, and returns the ids of the receives since the request's
    /// `synced_block_height` along with the chain tip height synced to. The
    /// regular sync does not watch exclusive addresses, so this is how their
    /// receives are recorded. Errors if the address is not one of the
    /// wallet's receive addresses.
    // Added in node-v0.10.9
    async fn check_address(
        &self,
        req: NodeCheckAddressRequest,
    ) -> Result<NodeCheckAddressResponse, NodeApiError>;

    /// POST /lexe/wait_bgp_quiescent [`Empty`] -> [`Empty`]
    ///
    /// Waits for the test node's background processor to become quiescent.
    async fn wait_bgp_quiescent(&self) -> Result<Empty, NodeApiError>;

    /// POST /lexe/test_event [`TestEventOp`] -> [`Empty`]
    ///
    /// Calls the corresponding `TestEventReceiver` method.
    /// This endpoint can only be called by one caller at any one time.
    /// Does nothing and returns an error if called in prod.
    async fn test_event(&self, op: &TestEventOp)
    -> Result<Empty, NodeApiError>;

    /// GET /lexe/shutdown [`UserPkStruct`] -> [`Empty`]
    ///
    /// Not to be confused with [`LexeMegaApi::shutdown_mega`].
    async fn shutdown_run(
        &self,
        user_pk: UserPk,
    ) -> Result<Empty, NodeApiError>;

    /// POST /lexe/create_invoice [`CreateInvoiceRequest`] ->
    /// [`CreateInvoiceResponse`]
    async fn create_invoice(
        &self,
        req: CreateInvoiceRequest,
    ) -> Result<CreateInvoiceResponse, NodeApiError>;

    /// POST /lexe/nwc_request [`UserPkStruct`] [`Bytes`] -> [`Bytes`]
    ///
    /// Request and response bodies are signed Nostr events encoded as JSON.
    /// The node verifies the request, decrypts and executes its command, and
    /// returns a signed event containing the encrypted response.
    ///
    /// Requests for another user fail with [`NodeErrorKind::WrongUserPk`]
    /// before running.
    ///
    /// [`NodeErrorKind::WrongUserPk`]: crate::error::NodeErrorKind::WrongUserPk
    async fn nwc_request(
        &self,
        user_pk: UserPk,
        req: Bytes,
    ) -> Result<Bytes, NodeApiError>;
}

/// Defines the API the runner exposes to mega nodes.
pub trait MegaRunnerApi {
    /// POST /mega/ready [`MegaPorts`] -> [`Empty`]
    ///
    /// Indicates this mega node is initialized and ready to load user nodes.
    async fn mega_ready(
        &self,
        ports: &MegaPorts,
    ) -> Result<Empty, RunnerApiError>;

    /// POST /mega/activity [`UserPkSet`] -> [`Empty`]
    ///
    /// Indicates the meganode received some activity from its users.
    async fn activity(
        &self,
        user_pks: HashSet<UserPk>,
    ) -> Result<Empty, RunnerApiError>;

    /// POST /mega/user_finished [`UserFinishedRequest`] -> [`Empty`]
    ///
    /// Notifies the runner that a user has shut down,
    /// and that the user's lease can be terminated.
    async fn user_finished(
        &self,
        req: &UserFinishedRequest,
    ) -> Result<Empty, RunnerApiError>;
}

/// The fiat rates API exposed by the backend to the node and LSP. This trait
/// is defined separately from the node/lsp backend API traits because
/// budget enforcement in `lexe-ln` needs to abstract over a generic
/// implementor of [`FiatRatesBackendApi`].
pub trait FiatRatesBackendApi {
    /// Get the latest BTC/fiat exchange rates for the requested currencies.
    /// Fails if a code with no known rate is requested.
    ///
    /// - Node: POST /node/v1/fiat_rates
    /// - LSP: POST /lsp/fiat_rates
    ///
    /// [`GetFiatRatesRequest`] -> [`FiatRates`]
    //
    // We use POST because the codes are a list, which doesn't fit query params.
    fn get_fiat_rates(
        &self,
        req: GetFiatRatesRequest,
    ) -> impl Future<Output = Result<FiatRates, BackendApiError>> + Send;
}

/// Defines the api that the backend exposes to the node.
pub trait NodeBackendApi {
    // --- Unauthenticated --- //

    /// GET /node/v1/user [`UserPkStruct`] -> [`MaybeUser`]
    async fn get_user(
        &self,
        user_pk: UserPk,
    ) -> Result<MaybeUser, BackendApiError>;

    /// GET /node/v1/sealed_seed [`SealedSeedId`] -> [`MaybeSealedSeed`]
    async fn get_sealed_seed(
        &self,
        data: &SealedSeedId,
    ) -> Result<MaybeSealedSeed, BackendApiError>;

    // --- Bearer authentication required --- //

    /// PUT /node/v1/sealed_seed [`SealedSeed`] -> [`Empty`]
    ///
    /// Idempotent: does nothing if the [`SealedSeedId`] already exists.
    async fn create_sealed_seed(
        &self,
        data: &SealedSeed,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// Delete all sealed seeds which have the given measurement and the user_pk
    /// of the authenticated user.
    ///
    /// DELETE /node/v1/sealed_seed [`MeasurementStruct`] -> [`Empty`]
    async fn delete_sealed_seeds(
        &self,
        measurement: Measurement,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// GET /node/v1/scids [`Empty`] -> [`Scids`]
    async fn get_scids(
        &self,
        auth: BearerAuthToken,
    ) -> Result<Scids, BackendApiError>;

    /// GET /node/v2/file [`VfsFileId`] -> [`Bytes`]
    async fn get_file(
        &self,
        file_id: &VfsFileId,
        token: BearerAuthToken,
    ) -> Result<Bytes, BackendApiError>;

    /// POST /node/v2/file [`VfsFileId`] (query) + [`Bytes`] (body) -> [`Empty`]
    async fn create_file(
        &self,
        file_id: &VfsFileId,
        data: bytes::Bytes,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// PUT /node/v2/file [`VfsFileId`] (query) + [`Bytes`] (body) -> [`Empty`]
    async fn upsert_file(
        &self,
        file_id: &VfsFileId,
        data: bytes::Bytes,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// DELETE /node/v1/file [`VfsFileId`] -> [`Empty`]
    ///
    /// Idempotent; deleting a nonexistent file is a no-op.
    async fn delete_file(
        &self,
        file_id: &VfsFileId,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// PUT /node/v1/file/batch [`UpsertOrDeleteFileBatchRequest`] -> [`Empty`]
    ///
    /// Atomically upserts and deletes a batch of files. Deleting a nonexistent
    /// file is a no-op.
    async fn upsert_or_delete_file_batch(
        &self,
        req: UpsertOrDeleteFileBatchRequest,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// GET /node/v2/directory [`VfsDirectory`] -> [`VfsDirectoryList`]
    async fn list_directory(
        &self,
        dir: &VfsDirectory,
        auth: BearerAuthToken,
    ) -> Result<VfsDirectoryList, BackendApiError>;

    /// PUT /node/v2/payments [`DbPaymentV2`] -> [`Empty`]
    #[deprecated(
        note = "since node-v0.10.4: Use upsert_payment_with_metadata instead"
    )]
    async fn upsert_payment(
        &self,
        payment: DbPaymentV2,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// PUT /node/v1/payments/with_metadata [`UpsertPaymentWithMetadataRequest`]
    ///                                  -> [`Empty`]
    ///
    /// Atomically upserts a payment, its optional metadata, and optional VFS
    /// files.
    async fn upsert_payment_with_metadata(
        &self,
        req: UpsertPaymentWithMetadataRequest,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// GET /node/v2/payments/id [`PaymentIdStruct`] -> [`MaybeDbPaymentV2`]
    async fn get_payment_by_id(
        &self,
        req: PaymentIdStruct,
        auth: BearerAuthToken,
    ) -> Result<MaybeDbPaymentV2, BackendApiError>;

    /// PUT /node/v2/payments/batch [`VecDbPaymentV2`] -> [`Empty`]
    ///
    /// ACID endpoint for upserting a batch of payments.
    async fn upsert_payment_batch(
        &self,
        payments: VecDbPaymentV2,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// PUT /node/v1/payments/with_metadata/batch
    ///   [`UpsertPaymentWithMetadataBatchRequest`] -> [`Empty`]
    ///
    /// Atomically upserts a batch of payments, their optional metadata, and
    /// optional VFS files.
    async fn upsert_payment_with_metadata_batch(
        &self,
        req: UpsertPaymentWithMetadataBatchRequest,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// POST /node/v1/payments/ids [`VecPaymentId`]
    ///                         -> [`VecDbPaymentV2`]
    ///
    /// Fetch a batch of payments by their [`PaymentId`]s.
    //
    // We use POST because there may be a lot of ids,
    // which might be too large to fit inside query params.
    async fn get_payments_by_ids(
        &self,
        req: &VecPaymentId,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentV2, BackendApiError>;

    /// GET /node/v1/payments/new [`GetNewPayments`] -> [`VecDbPaymentV1`]
    ///
    /// Sync a batch of new payments to local storage, optionally starting from
    /// a known [`PaymentCreatedIndex`] (exclusive).
    /// Results are in ascending order, by `(created_at, payment_id)`.
    /// See [`GetNewPayments`] for more info.
    #[deprecated(note = "since app-v0.8.9+29 and sdk-sidecar-v0.3.1: \
                         Use get_updated_payments instead")]
    // NOTE: This fn is used in the app->node handler for /app/payments/new, so
    // the node->backend client code must remain until all app and sdk-sidecar
    // clients have been updated.
    async fn get_new_payments(
        &self,
        req: GetNewPayments,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentV1, BackendApiError>;

    /// GET /node/v1/payments/updated [`GetUpdatedPayments`]
    ///                            -> [`VecDbPaymentV2`]
    async fn get_updated_payments(
        &self,
        req: GetUpdatedPayments,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentV2, BackendApiError>;

    /// GET /node/v2/payments/pending -> [`VecDbPaymentV2`]
    ///
    /// Fetches all pending payments.
    async fn get_pending_payments(
        &self,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentV2, BackendApiError>;

    /// GET /node/v1/payments/failed_onchain -> [`VecDbPaymentV2`]
    ///
    /// Fetches all failed onchain sends and receives.
    async fn get_failed_onchain_payments(
        &self,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentV2, BackendApiError>;

    /// PUT /node/v1/payments/metadata [`DbPaymentMetadata`] -> [`Empty`]
    async fn upsert_payment_metadata(
        &self,
        metadata: DbPaymentMetadata,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// PUT /node/v1/payments/metadata/batch [`VecDbPaymentMetadata`]
    ///                                   -> [`Empty`]
    ///
    /// ACID endpoint for upserting a batch of payments metadata.
    async fn upsert_payment_metadata_batch(
        &self,
        payments: VecDbPaymentMetadata,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// GET /node/v1/payments/metadata/id [`PaymentIdStruct`]
    ///                                -> [`MaybeDbPaymentMetadata`]
    ///
    /// Fetch a payment metadata by its [`PaymentId`].
    async fn get_payment_metadata_by_id(
        &self,
        req: PaymentIdStruct,
        token: BearerAuthToken,
    ) -> Result<MaybeDbPaymentMetadata, BackendApiError>;

    /// POST /node/v1/payments/metadata/ids [`VecPaymentId`]
    ///                                  -> [`VecDbPaymentMetadata`]
    ///
    /// Fetch a batch of payment metadata by their [`PaymentId`]s.
    //
    // We use POST because there may be a lot of ids,
    // which might be too large to fit inside query params.
    async fn get_payment_metadata_by_ids(
        &self,
        req: VecPaymentId,
        token: BearerAuthToken,
    ) -> Result<VecDbPaymentMetadata, BackendApiError>;

    /// GET /node/v1/payments/metadata/updated [`GetUpdatedPaymentMetadata`]
    ///                                     -> [`VecDbPaymentMetadata`]
    ///
    /// Get a batch of payment metadata in asc `(updated_at, payment_id)` order.
    async fn get_updated_payment_metadata(
        &self,
        req: GetUpdatedPaymentMetadata,
        auth: BearerAuthToken,
    ) -> Result<VecDbPaymentMetadata, BackendApiError>;

    /// GET /node/v2/human_bitcoin_address [`Empty`]
    ///                                 -> [`GetHumanBitcoinAddressResponse`]
    ///
    /// Fetches the node's **active** Human Bitcoin Address: their primary
    /// custom HBA if present, otherwise generated fallback, otherwise None.
    async fn get_human_bitcoin_address(
        &self,
        auth: BearerAuthToken,
    ) -> Result<GetHumanBitcoinAddressResponse, BackendApiError>;

    /// GET /node/v1/human_bitcoin_address [`Empty`]
    ///                                 -> [`HumanBitcoinAddressV1`]
    //
    // compat: nodes v0.9.3..=v0.9.10 use this to proxy app HBA fetches and
    // in the startup HBA offer v2 migration.
    // TODO(max): Remove once all nodes are >= v0.9.11
    #[deprecated(note = "since node-v0.9.11: \
                         Use get_human_bitcoin_address instead")]
    async fn get_human_bitcoin_address_v1(
        &self,
        auth: BearerAuthToken,
    ) -> Result<HumanBitcoinAddressV1, BackendApiError>;

    /// PUT /node/v2/human_bitcoin_address [`UpsertCustomHumanBitcoinAddress`]
    ///                                 -> [`UpsertHumanBitcoinAddressResponse`]
    ///
    /// Upserts the user's custom human Bitcoin address (username and offer).
    async fn upsert_custom_human_bitcoin_address(
        &self,
        req: UpsertCustomHumanBitcoinAddress,
        auth: BearerAuthToken,
    ) -> Result<UpsertHumanBitcoinAddressResponse, BackendApiError>;

    /// PUT /node/v1/human_bitcoin_address [`UpsertCustomHumanBitcoinAddress`]
    ///                                 -> [`HumanBitcoinAddressV1`]
    //
    // compat: nodes v0.9.5..=v0.9.10 use this in the startup HBA offer v2
    // migration; v0.9.11 still uses it to proxy legacy app HBA edits.
    // TODO(max): Remove once all nodes are >= v0.9.12
    #[deprecated(note = "since node-v0.9.12: \
                         Use upsert_custom_human_bitcoin_address instead")]
    async fn update_human_bitcoin_address_v1(
        &self,
        req: UpsertCustomHumanBitcoinAddress,
        auth: BearerAuthToken,
    ) -> Result<HumanBitcoinAddressV1, BackendApiError>;

    /// PUT /node/v1/generated_human_bitcoin_address
    ///   [`UpsertGeneratedHumanBitcoinAddress`] -> [`Empty`]
    ///
    /// Claims a generated human Bitcoin address for the given node, or
    /// refreshes its offer if it is already claimed.
    async fn upsert_generated_human_bitcoin_address(
        &self,
        req: UpsertGeneratedHumanBitcoinAddress,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// POST /node/v1/claim_generated_human_bitcoin_address
    ///   [`UpsertGeneratedHumanBitcoinAddress`] -> [`Empty`]
    //
    // compat: nodes v0.9.3..=v0.10.1 use this to claim generated HBAs.
    // TODO(max): Remove once all nodes are >= v0.10.2
    #[deprecated(note = "since node-v0.10.2: \
                         Use upsert_generated_human_bitcoin_address instead")]
    async fn claim_generated_human_bitcoin_address(
        &self,
        req: UpsertGeneratedHumanBitcoinAddress,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError> {
        self.upsert_generated_human_bitcoin_address(req, auth).await
    }

    /// GET /node/v1/generated_username [`Empty`]
    ///                              -> [`GetGeneratedUsernameResponse`]
    ///
    /// Generates an available username for the authenticated user without
    /// storing it. The username is derived deterministically from the
    /// user's `user_pk`, with collision handling via numeric suffixes.
    async fn get_generated_username(
        &self,
        auth: BearerAuthToken,
    ) -> Result<GetGeneratedUsernameResponse, BackendApiError>;

    /// GET /node/v1/nwc_clients [`Empty`] -> [`VecDbNwcClient`]
    ///
    /// Fetches the node's NWC clients and optionally filters by
    /// client_nostr_pk.
    async fn get_nwc_clients(
        &self,
        req: GetNwcClients,
        auth: BearerAuthToken,
    ) -> Result<VecDbNwcClient, BackendApiError>;

    /// PUT /node/v1/nwc_clients [`DbNwcClientFields`] -> [`DbNwcClient`]
    ///
    /// Upserts a NWC client in the database.
    async fn upsert_nwc_client(
        &self,
        req: DbNwcClientFields,
        auth: BearerAuthToken,
    ) -> Result<DbNwcClient, BackendApiError>;

    /// DELETE /node/v1/nwc_clients [`NostrPkStruct`] -> [`Empty`]
    ///
    /// Deletes a NWC client given its nostr client public key.
    async fn delete_nwc_client(
        &self,
        req: NostrPkStruct,
        auth: BearerAuthToken,
    ) -> Result<Empty, BackendApiError>;

    /// GET /node/v1/nwc_payments [`NwcListPayments`]
    ///                        -> [`NwcListPaymentsResponse`]
    ///
    /// Fetches a page of Lightning payments for NWC's `list_transactions`.
    async fn nwc_list_payments(
        &self,
        req: &NwcListPayments,
        auth: BearerAuthToken,
    ) -> Result<NwcListPaymentsResponse, BackendApiError>;
}

/// Defines the api that the LSP exposes to user nodes.
pub trait NodeLspApi {
    /// GET /node/v1/scids [`GetNewScidsRequest`] -> [`Scids`]
    async fn get_new_scids(
        &self,
        req: &GetNewScidsRequest,
    ) -> Result<Scids, LspApiError>;

    /// GET /node/v1/network_graph [`Empty`] -> [`Bytes`] (LDK-serialized graph)
    ///
    /// As of lsp-v0.10.13, the graph contains only routing data (no gossip
    /// messages or node addresses).
    ///
    /// Introduced in node-v0.6.8 and lsp-v0.6.29.
    async fn get_network_graph(&self) -> Result<Bytes, LspApiError>;

    /// GET /node/v1/graph_updates [`Empty`]
    ///                         -> [`Bytes`] (LDK-serialized graph updates)
    ///
    /// Returns the current routing state of channels and nodes that recently
    /// changed in the LSP's network graph, so meganodes can stay in sync.
    /// See `lexe_ln::graph_sync` for the wire format.
    ///
    /// Introduced in node-v0.10.10 and lsp-v0.10.13.
    async fn get_graph_updates(&self) -> Result<Bytes, LspApiError>;

    /// GET /node/v1/prob_scorer [`Empty`]
    ///                       -> [`Bytes`] (LDK-serialized probabilistic scorer)
    ///
    /// Introduced in node-v0.6.17 and lsp-v0.6.33.
    async fn get_prob_scorer(&self) -> Result<Bytes, LspApiError>;

    /// GET /node/v1/external_channels [`Empty`]
    ///                             -> [`GetExternalChannelsResponse`]
    ///
    /// Returns the LSP's usable announced channels, so user nodes can avoid
    /// routing over drained or closed LSP channels.
    ///
    /// Introduced in node-v0.10.8 and lsp-v0.10.10.
    async fn get_external_channels(
        &self,
    ) -> Result<GetExternalChannelsResponse, LspApiError>;

    /// POST /node/v2/payment_path [`Bytes`] (LDK-serialized [`Event`])
    ///                         -> [`Empty`]
    ///
    /// Sends an anonymized successful or failed payment path to the LSP to
    /// update Lexe's shared network graph and improve payment reliability.
    ///
    /// Originally introduced in node-v0.6.17 and lsp-v0.6.33. All node-v0.9.5
    /// and older have a subtle bug in how they anonymize payment paths, so
    /// we now ignore all payment path feedback from <=node-v0.9.5
    async fn payment_path(&self, event: &Event) -> Result<Empty, LspApiError>;
}

/// Defines the api that the nostr relay exposes to user nodes.
pub trait NodeRelayApi {
    /// POST /node/v1/nwc_event [`Bytes`] -> [`Empty`]
    ///
    /// The body is a signed NWC info event (kind 13194) or notification (kind
    /// 23196 or 23197), encoded as JSON. The relay accepts it only if it's
    /// fresh and signed by the wallet key of the single valid client it
    /// `p`-tags. `Ok` means the relay accepted the event for fan-out to its
    /// subscriptions, not that any client received it.
    async fn nwc_event(&self, event: Bytes) -> Result<Empty, RelayApiError>;
}

/// Defines the api that the runner exposes to the user node.
pub trait NodeRunnerApi {
    /// POST /node/renew_lease [`UserLeaseRenewalRequest`] -> [`Empty`]
    ///
    /// Renew's a user node's lease with the megarunner.
    async fn renew_lease(
        &self,
        req: &UserLeaseRenewalRequest,
    ) -> Result<Empty, RunnerApiError>;

    /// POST /node/sync_success [`UserPkStruct`] -> [`Empty`]
    ///
    /// Indicates the node successfully completed sync.
    async fn sync_succ(&self, user_pk: UserPk)
    -> Result<Empty, RunnerApiError>;
}

/// Defines the api that the gateway exposes to the internet.
pub trait PublicGatewayApi {
    /// Get the LNURL pay request message, if any username has been set.
    /// Uses lnurl_callback endpoint as the callback.
    ///
    /// GET /.well-known/lnurlp/{username}
    async fn get_lnurl_pay_request(
        &self,
    ) -> Result<LnurlPayRequestWire, LnurlError>;

    /// Resolves the invoice given a LNURL pay request previously generated.
    /// Ciphertext is a base64 encoded string of the username and
    /// other metadata information.
    ///
    /// GET /public/v1/lnurl_callback/{encoded_params}
    async fn lnurl_callback(
        &self,
        req: LnurlCallbackRequest,
    ) -> Result<LnurlCallbackResponse, LnurlError>;

    /// Whether the invoice from a previous callback has been paid (LUD-21).
    ///
    /// GET /public/v1/lnurl_verify/{encoded_params}
    async fn lnurl_verify(&self) -> Result<LnurlVerifyResponse, LnurlError>;

    // The gateway also serves the LexeConnect mailbox here. It speaks raw
    // blob bytes and bare status codes per the LexeConnect spec, so it has
    // no methods in this trait; see `lexe_connect::mailbox`.
    //
    // - POST /mailbox?address={hex} -> 200 | 409 | 413 | 503
    // - GET /mailbox?address={hex} -> 200 | 404
}
