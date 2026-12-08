use std::{num::NonZeroU8, str::FromStr};

use anyhow::{Context, anyhow};
use flutter_rust_bridge::RustOpaqueNom;
use lexe::{
    types::{
        auth::UserPk,
        command::{
            BitcoinOrFiat as BitcoinOrFiatRs,
            BudgetResetInterval as BudgetResetIntervalRs,
            CancelPaymentRequest as CancelPaymentRequestRs,
            CashAppBuyRequest as CashAppBuyRequestRs,
            CreateClientRequest as CreateClientRequestRs,
            RevokeClientRequest as RevokeClientRequestRs,
            UpdatePersonalNoteRequest as UpdatePersonalNoteRequestRs,
            WithdrawLnurlRequest as WithdrawLnurlRequestRs,
        },
    },
    util::ByteArray,
    wallet::LexeWallet,
};
use lexe_api::{
    def::{UserGatewayApi, UserNodeRunApi},
    models::command::{
        OpenChannelPreflightRequest as OpenChannelPreflightRequestRs,
        OpenChannelRequest as OpenChannelRequestRs,
        PayInvoiceRequest as PayInvoiceRequestRs,
        PayOfferRequest as PayOfferRequestRs,
        PayOnchainRequest as PayOnchainRequestRs,
        UpdateUserSettingsRequest as UpdateUserSettingsRequestRs,
    },
    types::{
        Empty,
        lnurl::LnurlPayRequest as LnurlPayRequestRs,
        payments::{PaymentCreatedIndex as PaymentCreatedIndexRs, PaymentId},
    },
};
use lexe_common::{
    api::fiat_rates::IsoCurrencyCode, env::DeployEnv, ln::amount::Amount,
};
use lexe_connect::{
    http::LexeConnectClient,
    request::{
        BudgetCurrency, BudgetResetInterval as ConnectBudgetResetInterval,
        CredentialRequest,
    },
    response::{GrantedBudget, GrantedReset},
    wallet::{DeliveryAction, Outcome},
};
use lexe_crypto::rng::SysRng;
use lexe_std::Apply;
use tracing::instrument;

use crate::ffi::{
    api::{
        CancelPaymentRequest, CloseChannelPreflightRequest,
        CloseChannelPreflightResponse, CloseChannelRequest,
        CreateClientRequest, CreateClientResponse, CreateInvoiceRequest,
        CreateInvoiceResponse, CreateOfferRequest, CreateOfferResponse,
        FiatRates, GetHumanBitcoinAddressResponse, ListChannelsResponse,
        NodeInfo, OnchainDescriptorsInfo, OpenChannelPreflightRequest,
        OpenChannelPreflightResponse, OpenChannelRequest, OpenChannelResponse,
        PayInvoicePreflightRequest, PayInvoicePreflightResponse,
        PayInvoiceRequest, PayInvoiceResponse, PayOfferPreflightRequest,
        PayOfferPreflightResponse, PayOfferRequest, PayOfferResponse,
        PayOnchainPreflightRequest, PayOnchainPreflightResponse,
        PayOnchainRequest, PayOnchainResponse, PaymentSyncSummary,
        RevokeClientRequest, UpdatePersonalNote, UpdateUserSettingsRequest,
        UserSettings, WithdrawLnurlRequest,
    },
    app_data::AppDataDb,
    settings::SettingsDb,
    types::{
        AppUserInfo, AuthMethod, BackupInfo, BestPaymentUriMethods, Budget,
        ClaimMethod, Config, CredentialDecision, GDriveSignupCredentials,
        Invoice, LnurlAuthRequest, LnurlPayRequest, Network, Payment,
        PaymentCreatedIndex, PaymentMethod, RevocableClient, RootSeed, Scope,
        ShortPayment, Username,
    },
};
pub(crate) use crate::{
    app::App, app_data::AppDataRs, db::WritebackDb as WritebackDbRs,
    settings::SettingsRs,
};

/// The `AppHandle` is a Dart representation of an [`App`] instance.
pub struct AppHandle {
    pub inner: RustOpaqueNom<App>,
}

impl AppHandle {
    fn new(app: App) -> Self {
        Self {
            inner: RustOpaqueNom::new(app),
        }
    }

    pub async fn load(config: Config) -> anyhow::Result<Option<AppHandle>> {
        config.validate();

        App::load(
            config.env_config(),
            config.env_db_config(),
            config.use_mock_secret_store,
        )
        .await
        .context("Failed to load saved App state")?
        .map(Self::new)
        .apply(Ok)
    }

    pub async fn provision(&self) -> anyhow::Result<()> {
        self.inner.provision().await
    }

    pub async fn setup_gdrive(
        &self,
        gdrive_signup_credentials: GDriveSignupCredentials,
    ) -> anyhow::Result<()> {
        self.inner
            .setup_gdrive(
                &gdrive_signup_credentials.backup_password,
                gdrive_signup_credentials.google_auth_code,
            )
            .await
    }

    pub async fn restore(
        config: Config,
        google_auth_code: Option<String>,
        root_seed: RootSeed,
    ) -> anyhow::Result<AppHandle> {
        config.validate();

        // Ignored in local dev.
        //
        // Single-use `serverAuthCode` from Google OAuth 2 consent flow, used by
        // the enclave to get access+refresh tokens.
        let google_auth_code = match DeployEnv::from(config.deploy_env) {
            DeployEnv::Dev => None,
            DeployEnv::Prod | DeployEnv::Staging => google_auth_code,
        };

        App::restore(
            config.env_config(),
            config.env_db_config(),
            config.use_mock_secret_store,
            google_auth_code,
            &root_seed.sdk,
        )
        .await
        .context("Failed to restore wallet")
        .map(Self::new)
    }

    pub async fn signup(
        config: Config,
        root_seed: RootSeed,
        partner: Option<String>,
        gdrive_signup_creds: Option<GDriveSignupCredentials>,
    ) -> anyhow::Result<AppHandle> {
        config.validate();

        // When user signs up with active Google Drive backup, this contains
        // the backup password + single-use `serverAuthCode` from Google OAuth 2
        // consent flow, used by the enclave to get access+refresh tokens.
        let (backup_password, google_auth_code) =
            match config.wallet_env().deploy_env {
                DeployEnv::Prod | DeployEnv::Staging => {
                    let backup_password = gdrive_signup_creds
                        .as_ref()
                        .map(|c| c.backup_password.clone());
                    let google_auth_code =
                        gdrive_signup_creds.map(|c| c.google_auth_code);
                    (backup_password, google_auth_code)
                }
                // Ignored in local dev.
                DeployEnv::Dev => (None, None),
            };

        let partner: Option<UserPk> = partner
            .map(|p| UserPk::from_hex(&p))
            .transpose()
            .context("Failed to parse partner id")?;

        App::signup(
            config.env_config(),
            config.env_db_config(),
            config.use_mock_secret_store,
            &root_seed.sdk,
            partner,
            backup_password.as_deref(),
            google_auth_code,
        )
        .await
        .context("Failed to generate and signup new wallet")
        .map(Self::new)
    }

    /// flutter_rust_bridge:sync
    pub fn settings_db(&self) -> SettingsDb {
        SettingsDb::new(self.inner.settings_db())
    }

    /// flutter_rust_bridge:sync
    pub fn app_data_db(&self) -> AppDataDb {
        AppDataDb::new(self.inner.app_data_db())
    }

    /// flutter_rust_bridge:sync
    pub fn wallet_user(&self) -> AppUserInfo {
        let (user_pk, node_pk, node_pk_proof) = self.inner.wallet_user();
        AppUserInfo {
            user_pk,
            node_pk,
            node_pk_proof,
        }
    }

    #[instrument(skip_all, name = "(node-info)")]
    pub async fn node_info(&self) -> anyhow::Result<NodeInfo> {
        self.inner
            .node_client()?
            .node_info()
            .await
            .map(NodeInfo::from)
            .map_err(anyhow::Error::new)
    }

    /// Get the on-chain wallet's output descriptors.
    #[instrument(skip_all, name = "(onchain-descriptors)")]
    pub async fn onchain_descriptors(
        &self,
    ) -> anyhow::Result<OnchainDescriptorsInfo> {
        self.inner
            .node_client()?
            .debug_info()
            .await
            .map(OnchainDescriptorsInfo::from)
            .map_err(anyhow::Error::new)
    }

    /// Get the user's node settings.
    #[instrument(skip_all, name = "(user-settings)")]
    pub async fn get_user_settings(&self) -> anyhow::Result<UserSettings> {
        self.inner
            .node_client()?
            .get_user_settings()
            .await
            .map(UserSettings::from)
            .map_err(anyhow::Error::new)
    }

    /// Update the user's node settings. Settings left as `null` are unchanged.
    #[instrument(skip_all, name = "(update-user-settings)")]
    pub async fn update_user_settings(
        &self,
        req: UpdateUserSettingsRequest,
    ) -> anyhow::Result<UserSettings> {
        let req = UpdateUserSettingsRequestRs::try_from(req)?;
        self.inner
            .node_client()?
            .update_user_settings(req)
            .await
            .map(UserSettings::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(list-channels)")]
    pub async fn list_channels(&self) -> anyhow::Result<ListChannelsResponse> {
        self.inner
            .node_client()?
            .list_channels()
            .await
            .map(ListChannelsResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(open-channel)")]
    pub async fn open_channel(
        &self,
        req: OpenChannelRequest,
    ) -> anyhow::Result<OpenChannelResponse> {
        let req = OpenChannelRequestRs::try_from(req)?;
        self.inner
            .node_client()?
            .open_channel(req)
            .await
            .map(OpenChannelResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(open-channel-preflight)")]
    pub async fn open_channel_preflight(
        &self,
        req: OpenChannelPreflightRequest,
    ) -> anyhow::Result<OpenChannelPreflightResponse> {
        let req = OpenChannelPreflightRequestRs::try_from(req)?;
        self.inner
            .node_client()?
            .open_channel_preflight(req)
            .await
            .map(OpenChannelPreflightResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(close-channel)")]
    pub async fn close_channel(
        &self,
        req: CloseChannelRequest,
    ) -> anyhow::Result<()> {
        self.inner
            .node_client()?
            .close_channel(req.try_into()?)
            .await
            .map(|Empty {}| ())
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(close-channel-preflight)")]
    pub async fn close_channel_preflight(
        &self,
        req: CloseChannelPreflightRequest,
    ) -> anyhow::Result<CloseChannelPreflightResponse> {
        self.inner
            .node_client()?
            .close_channel_preflight(req.try_into()?)
            .await
            .map(CloseChannelPreflightResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(fiat-rates)")]
    pub async fn fiat_rates(&self) -> anyhow::Result<FiatRates> {
        self.inner
            .gateway_client()
            .get_fiat_rates()
            .await
            .map(FiatRates::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-onchain)")]
    pub async fn pay_onchain(
        &self,
        req: PayOnchainRequest,
    ) -> anyhow::Result<PayOnchainResponse> {
        let req = PayOnchainRequestRs::try_from(req)?;
        let client_payment_id = req.client_payment_id;
        self.inner
            .node_client()?
            .pay_onchain(req)
            .await
            .map(|resp| {
                PayOnchainResponse::from_client_payment_id_and_response(
                    client_payment_id,
                    resp,
                )
            })
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-onchain-preflight)")]
    pub async fn pay_onchain_preflight(
        &self,
        req: PayOnchainPreflightRequest,
    ) -> anyhow::Result<PayOnchainPreflightResponse> {
        self.inner
            .node_client()?
            .pay_onchain_preflight(req.try_into()?)
            .await
            .map(PayOnchainPreflightResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(get-next-unused-address)")]
    pub async fn get_next_unused_address(&self) -> anyhow::Result<String> {
        self.inner
            .wallet()?
            .get_next_unused_address()
            .await
            .map(|resp| resp.address.assume_checked_ref().to_string())
    }

    #[instrument(skip_all, name = "(create-invoice)")]
    pub async fn create_invoice(
        &self,
        req: CreateInvoiceRequest,
    ) -> anyhow::Result<CreateInvoiceResponse> {
        self.inner
            .node_client()?
            .create_invoice(req.try_into()?)
            .await
            // TODO(phlip9): return new PaymentCreatedIndex
            .map(CreateInvoiceResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-invoice-preflight)")]
    pub async fn pay_invoice_preflight(
        &self,
        req: PayInvoicePreflightRequest,
    ) -> anyhow::Result<PayInvoicePreflightResponse> {
        self.inner
            .node_client()?
            .pay_invoice_preflight(req.try_into()?)
            .await
            .map(PayInvoicePreflightResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-invoice)")]
    pub async fn pay_invoice(
        &self,
        req: PayInvoiceRequest,
    ) -> anyhow::Result<PayInvoiceResponse> {
        let req = PayInvoiceRequestRs::try_from(req)?;
        let id = req.invoice.payment_id();
        self.inner
            .node_client()?
            .pay_invoice(req)
            .await
            .map(|resp| PayInvoiceResponse::from_id_and_response(id, resp))
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(create-offer)")]
    pub async fn create_offer(
        &self,
        req: CreateOfferRequest,
    ) -> anyhow::Result<CreateOfferResponse> {
        self.inner
            .node_client()?
            .create_offer(req.try_into()?)
            .await
            .map(CreateOfferResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-offer-preflight)")]
    pub async fn pay_offer_preflight(
        &self,
        req: PayOfferPreflightRequest,
    ) -> anyhow::Result<PayOfferPreflightResponse> {
        self.inner
            .node_client()?
            .pay_offer_preflight(req.try_into()?)
            .await
            .map(PayOfferPreflightResponse::from)
            .map_err(anyhow::Error::new)
    }

    #[instrument(skip_all, name = "(pay-offer)")]
    pub async fn pay_offer(
        &self,
        req: PayOfferRequest,
    ) -> anyhow::Result<PayOfferResponse> {
        let req = PayOfferRequestRs::try_from(req)?;
        let id = PaymentId::OfferSend(req.client_payment_id);
        self.inner
            .node_client()?
            .pay_offer(req)
            .await
            .map(|resp| PayOfferResponse::from_id_and_response(id, resp))
            .map_err(anyhow::Error::new)
    }

    /// Clear both the local payment state and the on-disk payment db.
    pub fn clear_payment_db(&self) -> anyhow::Result<()> {
        self.inner
            .payments_db()
            .clear()
            .context("Failed to clear PaymentDb")
    }

    /// Sync the local payment DB to the remote node.
    pub async fn sync_payments(&self) -> anyhow::Result<PaymentSyncSummary> {
        self.inner
            .sync_payments()
            .await
            .map(PaymentSyncSummary::from)
    }

    /// flutter_rust_bridge:sync
    pub fn get_payment_by_created_index(
        &self,
        created_idx: PaymentCreatedIndex,
    ) -> Option<Payment> {
        let created_idx = PaymentCreatedIndexRs::try_from(created_idx).ok()?;
        self.inner
            .payments_db()
            .get_payment_by_id(&created_idx.id)
            .map(|p| Payment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_short_payment_by_scroll_index(
        &self,
        scroll_idx: usize,
    ) -> Option<ShortPayment> {
        self.inner
            .payments_db()
            .get_payment_by_scroll_idx(scroll_idx)
            .map(|p| ShortPayment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_pending_short_payment_by_scroll_index(
        &self,
        scroll_idx: usize,
    ) -> Option<ShortPayment> {
        self.inner
            .payments_db()
            .get_pending_payment_by_scroll_idx(scroll_idx)
            .map(|p| ShortPayment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_finalized_short_payment_by_scroll_index(
        &self,
        scroll_idx: usize,
    ) -> Option<ShortPayment> {
        self.inner
            .payments_db()
            .get_finalized_payment_by_scroll_idx(scroll_idx)
            .map(|p| ShortPayment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_pending_not_junk_short_payment_by_scroll_index(
        &self,
        scroll_idx: usize,
    ) -> Option<ShortPayment> {
        self.inner
            .payments_db()
            .get_pending_not_junk_payment_by_scroll_idx(scroll_idx)
            .map(|p| ShortPayment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_finalized_not_junk_short_payment_by_scroll_index(
        &self,
        scroll_idx: usize,
    ) -> Option<ShortPayment> {
        self.inner
            .payments_db()
            .get_finalized_not_junk_payment_by_scroll_idx(scroll_idx)
            .map(|p| ShortPayment::from(&p))
    }

    /// flutter_rust_bridge:sync
    pub fn get_num_payments(&self) -> usize {
        self.inner.payments_db().num_payments()
    }

    /// flutter_rust_bridge:sync
    pub fn get_num_pending_payments(&self) -> usize {
        self.inner.payments_db().num_pending()
    }

    /// flutter_rust_bridge:sync
    pub fn get_num_finalized_payments(&self) -> usize {
        self.inner.payments_db().num_finalized()
    }

    /// flutter_rust_bridge:sync
    pub fn get_num_pending_not_junk_payments(&self) -> usize {
        self.inner.payments_db().num_pending_not_junk()
    }

    /// flutter_rust_bridge:sync
    pub fn get_num_finalized_not_junk_payments(&self) -> usize {
        self.inner.payments_db().num_finalized_not_junk()
    }

    #[instrument(skip_all, name = "(update-personal-note)")]
    pub async fn update_personal_note(
        &self,
        req: UpdatePersonalNote,
    ) -> anyhow::Result<()> {
        let req = UpdatePersonalNoteRequestRs::try_from(req)?;
        self.inner.wallet()?.update_personal_note(req).await
    }

    #[instrument(skip_all, name = "(cancel-payment)")]
    pub async fn cancel_payment(
        &self,
        req: CancelPaymentRequest,
    ) -> anyhow::Result<()> {
        let req = CancelPaymentRequestRs::try_from(req)?;
        self.inner.wallet()?.cancel_payment(req).await
    }

    #[instrument(skip_all, name = "(create-client)")]
    pub async fn create_client(
        &self,
        req: CreateClientRequest,
    ) -> anyhow::Result<CreateClientResponse> {
        let req = CreateClientRequestRs::try_from(req)?;
        self.inner
            .wallet()?
            .create_client(req)
            .await
            .map(CreateClientResponse::from)
    }

    #[instrument(skip_all, name = "(list-clients)")]
    pub async fn list_clients(&self) -> anyhow::Result<Vec<RevocableClient>> {
        let resp = self.inner.wallet()?.list_clients().await?;
        let clients = resp
            .clients
            .into_values()
            .map(RevocableClient::from)
            .collect();
        Ok(clients)
    }

    #[instrument(skip_all, name = "(revoke-client)")]
    pub async fn revoke_client(
        &self,
        req: RevokeClientRequest,
    ) -> anyhow::Result<()> {
        let req = RevokeClientRequestRs::try_from(req)?;
        let _resp = self.inner.wallet()?.revoke_client(req).await?;
        Ok(())
    }

    #[instrument(skip_all, name = "(list-broadcasted-txs)")]
    pub async fn list_broadcasted_txs(&self) -> anyhow::Result<String> {
        let resp = self
            .inner
            .node_client()?
            .list_broadcasted_txs()
            .await
            .map_err(anyhow::Error::new)?;
        serde_json::to_string_pretty(&resp)
            .context("Failed to serialize broadcasted txs")
    }

    #[instrument(skip_all, name = "(backup-info)")]
    pub async fn backup_info(&self) -> anyhow::Result<BackupInfo> {
        let resp = self.inner.node_client()?.backup_info().await?;
        let backup_info = BackupInfo::from(resp);
        Ok(backup_info)
    }

    /// Resolve a (possible) [`PaymentUri`] string that we just scanned/pasted
    /// into the best method of each kind, for us to pay, claim, or approve.
    ///
    /// [`PaymentUri`]: lexe_payment_uri::PaymentUri
    #[instrument(skip_all, name = "(resolve-best)")]
    pub async fn resolve_best(
        &self,
        network: Network,
        uri_str: String,
    ) -> anyhow::Result<BestPaymentUriMethods> {
        let payment_uri = lexe_payment_uri::PaymentUri::parse(&uri_str)
            .context("Unrecognized payment code")?;

        let best = lexe_payment_uri::resolve_best(
            self.inner.bip353_client(),
            self.inner.lnurl_client(),
            network.into(),
            payment_uri,
        )
        .await?;
        Ok(BestPaymentUriMethods {
            payment_method: best.payment_method.map(PaymentMethod::from),
            claim_method: best.claim_method.map(ClaimMethod::from),
            auth_method: best
                .auth_method
                .map(AuthMethod::try_from)
                .transpose()?,
        })
    }

    /// Respond to a LexeConnect credential request and deliver the response.
    /// Returns the `redirect_uri` to open, if the request uses one.
    #[instrument(skip_all, name = "(respond-credential-request)")]
    pub async fn respond_credential_request(
        &self,
        connection_string: String,
        decision: CredentialDecision,
    ) -> anyhow::Result<Option<String>> {
        let request = CredentialRequest::parse(&connection_string)
            .context("Invalid connection string")?;

        // Create the credential if approved. A failure to create the credential
        // is still delivered, so the requester doesn't wait on a response that
        // never comes.
        let (outcome, create_err) = match decision {
            CredentialDecision::Reject => (Outcome::Rejected, None),
            CredentialDecision::Approve {
                label,
                expires_at,
                budget,
            } => {
                // Just after launch, the app is still provisioning. Wait
                // rather than deliver that as a failure.
                let wallet = self.inner.wait_for_wallet().await?;

                match Self::create_lexe_connect_credential(
                    wallet, &request, label, expires_at, budget,
                )
                .await
                {
                    Ok(outcome) => (outcome, None),
                    Err(err) =>
                        (Outcome::Failed(format!("{err:#}")), Some(err)),
                }
            }
        };

        let action = request
            .respond(&mut SysRng::new(), outcome)
            .context("Failed to build response")?;
        let redirect_uri = match action {
            DeliveryAction::Redirect(uri) => Some(uri),
            DeliveryAction::Http(delivery) => {
                let client = LexeConnectClient::new(self.inner.deploy_env())?;
                client.deliver(&delivery).await?;
                None
            }
        };

        match create_err {
            Some(err) => Err(err.context("Failed to create credential")),
            None => Ok(redirect_uri),
        }
    }

    /// Create the credential a LexeConnect `request` asks for.
    async fn create_lexe_connect_credential(
        wallet: &LexeWallet,
        request: &CredentialRequest,
        label: Option<String>,
        expires_at: Option<i64>,
        budget: Option<Budget>,
    ) -> anyhow::Result<Outcome> {
        let params = &request.params;
        Budget::check_user_budget(params, budget.as_ref())?;
        let scopes = params
            .scopes
            .iter()
            .map(|s| {
                Scope::from_string_id(s.clone())
                    .with_context(|| format!("Unknown scope: {s}"))
            })
            .collect::<anyhow::Result<_>>()?;
        let req = CreateClientRequest {
            expires_at,
            label,
            scopes,
            budget,
        };
        let req = CreateClientRequestRs {
            permissions: params.permissions.iter().cloned().collect(),
            ..CreateClientRequestRs::try_from(req)?
        };
        let expires_at = req.expires_at;
        let resp = wallet.create_client(req).await?;

        // Echo the granted budget from the created client's info.
        let budget = match resp.budget {
            Some(info) => {
                let (limit, currency) = match info.limit {
                    BitcoinOrFiatRs::Bitcoin(amount) =>
                        (amount.sats().normalize(), BudgetCurrency::Sats),
                    BitcoinOrFiatRs::Fiat { amount, currency } => {
                        let code = IsoCurrencyCode::from_str(&currency)
                            .map_err(|e| {
                                anyhow!(
                                    "Invalid fiat currency {currency:?}: {e}"
                                )
                            })?;
                        (amount, BudgetCurrency::Fiat(code))
                    }
                };
                let reset = match info.reset {
                    Some(reset) => Some(GrantedReset {
                        interval: match reset.interval {
                            BudgetResetIntervalRs::Daily =>
                                ConnectBudgetResetInterval::Daily,
                            BudgetResetIntervalRs::Weekly =>
                                ConnectBudgetResetInterval::Weekly,
                            BudgetResetIntervalRs::Monthly =>
                                ConnectBudgetResetInterval::Monthly,
                            BudgetResetIntervalRs::Yearly =>
                                ConnectBudgetResetInterval::Yearly,
                        },
                        interval_count: NonZeroU8::new(reset.interval_count)
                            .context(
                                "Budget interval count must be at least 1",
                            )?,
                        utc_offset_mins: reset.utc_offset_mins,
                        next_reset: reset.next_reset,
                    }),
                    None => None,
                };
                Some(GrantedBudget {
                    limit,
                    currency,
                    reset,
                })
            }
            None => None,
        };

        Ok(Outcome::Approved {
            credential: resp.client_credentials.export_string(),
            expires_at,
            budget,
        })
    }

    /// Approve an LNURL-auth request.
    #[instrument(skip_all, name = "(approve-lnurl-auth)")]
    pub async fn approve_lnurl_auth(
        &self,
        request: LnurlAuthRequest,
    ) -> anyhow::Result<()> {
        let auth_req = lexe_payment_uri::LnurlAuthRequest::try_from(request)?;
        let root_seed = self.inner.read_root_seed()?;
        self.inner
            .lnurl_client()
            .resolve_auth_request(&auth_req, root_seed.unstable())
            .await
    }

    /// Resolve a [`LnurlPayRequest`] that we just received + the amount in
    /// msats. After resolving, we can use the [`Invoice`] to pay the
    /// invoice.
    pub async fn resolve_lnurl_pay_request(
        &self,
        req: LnurlPayRequest,
        amount_msats: u64,
        comment: Option<String>,
    ) -> anyhow::Result<Invoice> {
        let pay_req = LnurlPayRequestRs::from(req);

        let lx_invoice = self
            .inner
            .lnurl_client()
            .resolve_pay_request(
                &pay_req,
                Amount::from_msat(amount_msats),
                comment.as_deref(),
            )
            .await?
            .invoice;
        Ok(Invoice::from(lx_invoice))
    }

    /// Withdraw from an LNURL using an [`LnurlWithdrawRequest`].
    ///
    /// [`LnurlWithdrawRequest`]: crate::ffi::types::LnurlWithdrawRequest
    pub async fn withdraw_lnurl(
        &self,
        req: WithdrawLnurlRequest,
    ) -> anyhow::Result<Payment> {
        let req = WithdrawLnurlRequestRs::from(req);
        let resp = self.inner.wallet()?.withdraw_lnurl(req).await?;
        Ok(Payment::from(resp))
    }

    /// Buy Bitcoin with Cash App. Returns a Cash App URL; redirect the user
    /// there to complete the purchase. The amount must be >= 5000 sats.
    #[instrument(skip_all, name = "(buy-with-cash-app)")]
    pub async fn buy_with_cash_app(
        &self,
        amount_sats: u64,
    ) -> anyhow::Result<String> {
        let amount = Amount::try_from_sats_u64(amount_sats)?;
        let req = CashAppBuyRequestRs { amount };
        let resp = self.inner.wallet()?.buy_with_cash_app(req).await?;
        Ok(resp.redirect_url)
    }

    /// Get the user's [`GetHumanBitcoinAddressResponse`].
    #[instrument(skip_all, name = "(get-human-bitcoin-address)")]
    pub async fn get_human_bitcoin_address(
        &self,
    ) -> anyhow::Result<GetHumanBitcoinAddressResponse> {
        let resp = self.inner.wallet()?.get_human_bitcoin_address().await?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }

    /// Claim or update the user's custom Human Bitcoin Address.
    #[instrument(skip_all, name = "(update-human-bitcoin-address)")]
    pub async fn update_human_bitcoin_address(
        &self,
        username: Username,
    ) -> anyhow::Result<GetHumanBitcoinAddressResponse> {
        let username = username.into_inner();
        let resp = self
            .inner
            .wallet()?
            .update_human_bitcoin_address(&username)
            .await?;
        Ok(GetHumanBitcoinAddressResponse::from(resp))
    }
}
