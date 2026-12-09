//! # Node persister
//!
//! ## Channel manager & channel monitor persistence
//!
//! Previously, all writes were persisted immediately in both GDrive and Lexe
//! DB. However, since GDrive takes 2.5s for some writes and multiple writes are
//! needed per payment, we saw unacceptable payment latencies of 30s+.
//!
//! As a temporary workaround, we currently treat Lexe's DB as the 'primary'
//! data store.
//!
//! Reads: Read from just Lexe's DB. This is required for safety, since
//! asynchronous writes may fail long after many Lexe DB updates have already
//! been persisted - it's not safe revert to very old states.
//!
//! Writes: When persisting the channel manager or channel monitor, we consider
//! Lexe's DB to be the 'primary' data store, so we return to the caller once
//! persistence in Lexe's DB is complete. However, we also trigger a task to
//! backup the channel state to GDrive/VSS asynchronously. This sacrifices some
//! rollback-resistance for significantly improved latency.
//!
//! In the future, we will persist all critical channel state onto multiple
//! independent (and thus rollback-resistant) VSS servers. Asynchronous backups
//! to GDrive will still be available as an option to our users.
//!
//! ### In detail
//!
//! Channel manager:
//! - Read: Read from Lexe DB.
//! - Write: Write to Lexe DB and queue configured backups.
//!
//! Channel monitors:
//! - Read: Read from Lexe DB.
//! - Write: Write to Lexe DB and queue configured backups.
//! - Archive: Copy the primary monitor to the archive namespace, queue backups,
//!   then delete the primary live monitor.

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
    sync::Arc,
    time::SystemTime,
};

use anyhow::{Context, ensure};
use async_trait::async_trait;
use futures::FutureExt;
use gdrive::{GoogleVfs, GvfsRoot, oauth2::GDriveCredentials};
use lexe_api::{
    auth::BearerAuthenticator,
    budget::{Budget, ClientBudgets, ClientPk, PersistedBudget},
    def::NodeBackendApi,
    error::{BackendApiError, BackendErrorKind},
    models::{
        command::{
            GetHumanBitcoinAddressResponse, GetNewPayments,
            GetUpdatedPaymentMetadata, GetUpdatedPayments, PaymentIdStruct,
            VecPaymentId,
        },
        nwc::{
            DbNwcClient, DbNwcClientFields, GetNwcClients, NostrPk,
            NostrPkStruct, NwcListPayments, NwcListPaymentsResponse,
        },
    },
    types::{
        Empty,
        payments::{
            BasicPaymentV1, BasicPaymentV2, DbPaymentMetadata, DbPaymentV2,
            DbPaymentWithMetadata, PaymentId,
            UpsertPaymentWithMetadataBatchRequest,
            UpsertPaymentWithMetadataRequest, VecDbPaymentMetadata,
            VecDbPaymentV2,
        },
        retries::Retries,
    },
    vfs::{
        self, SINGLETON_DIRECTORY, UpsertOrDeleteFileBatchRequest, Vfs,
        VfsDirectory, VfsDirectoryList, VfsFile, VfsFileId,
    },
};
use lexe_common::{
    api::{
        auth::{BearerAuthToken, LexeScope},
        user::{Scid, Scids},
    },
    ln::channel::LxMonitorName,
    time::TimestampMs,
};
use lexe_crypto::{
    aes::AesMasterKey,
    rng::{Crng, SysRng},
};
use lexe_ln::{
    alias::{ChannelMonitorType, LexeChainMonitorType, SignerType},
    channel_monitor::{
        self, ArchivedChannelAliasGuard, ChannelMonitorPersisterCommand,
        ChannelMonitorUpdateKind,
    },
    payments::{
        self, PaymentMetadata, PaymentV2, PaymentWithMetadata,
        manager::{CheckedPayment, PersistedPayment},
        v1::PaymentV1,
    },
    persister::{
        self, BackupCommand, LightningPersisterMethods,
        PaymentsPersisterMethods,
    },
    traits::LexePersister,
    wallet::ChangeSet,
};
use lexe_tokio::{notify_once::NotifyOnce, task::LxTask};
use lightning::{
    chain::{
        ChannelMonitorUpdateStatus, chainmonitor::Persist,
        channelmonitor::ChannelMonitorUpdate,
    },
    util::{persist::MonitorName, ser::Writeable},
};
use secrecy::{ExposeSecret, Secret};
use serde::Serialize;
use tokio::sync::mpsc;
use tracing::{debug, error, info, info_span, warn};

use crate::{approved_versions::ApprovedVersions, client::NodeBackendClient};

// Singleton objects use SINGLETON_DIRECTORY with a fixed filename
const GDRIVE_CREDENTIALS_FILENAME: &str = "gdrive_credentials";
const GVFS_ROOT_FILENAME: &str = "gvfs_root";

/// If there are more than 10 pending channel monitor updates, we'll log a warn.
const CHANNEL_MONITOR_PERSISTER_BACKLOG_WARN_THRESHOLD: usize = 10;

pub struct NodePersister {
    backend_api: Arc<NodeBackendClient>,
    authenticator: Arc<BearerAuthenticator>,
    vfs_master_key: Arc<AesMasterKey>,
    channel_monitor_persister_tx: mpsc::Sender<ChannelMonitorPersisterCommand>,
    backup_txs: Vec<mpsc::Sender<BackupCommand>>,
    eph_tasks_tx: mpsc::Sender<LxTask<()>>,
    archived_channel_alias_guard: ArchivedChannelAliasGuard,
    shutdown: NotifyOnce,
}

/// General helper for upserting well-formed [`VfsFile`]s.
pub(crate) async fn persist_file(
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    file: &VfsFile,
) -> anyhow::Result<()> {
    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    backend_api
        .upsert_file(&file.id, file.data.clone().into(), token)
        .await
        .context("Could not upsert file")?;

    Ok(())
}

/// Encrypts the [`GDriveCredentials`] to a [`VfsFile`] which can be persisted.
// Normally this function would do the upsert too, but the &GDriveCredentials is
// typically behind a tokio::sync::watch::Ref which is not Send.
#[inline]
pub(crate) fn encrypt_gdrive_credentials(
    rng: &mut impl Crng,
    vfs_master_key: &AesMasterKey,
    credentials: &GDriveCredentials,
) -> VfsFile {
    let file_id =
        VfsFileId::new(SINGLETON_DIRECTORY, GDRIVE_CREDENTIALS_FILENAME);
    persister::encrypt_json(rng, vfs_master_key, file_id, &credentials)
}

pub(crate) async fn read_gdrive_credentials(
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    vfs_master_key: &AesMasterKey,
) -> anyhow::Result<Option<GDriveCredentials>> {
    let file_id =
        VfsFileId::new(SINGLETON_DIRECTORY, GDRIVE_CREDENTIALS_FILENAME);
    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    match backend_api.get_file(&file_id, token).await {
        Ok(data) => {
            let file = VfsFile::from_parts(file_id.clone(), data);
            let credentials =
                persister::decrypt_json_file(vfs_master_key, &file_id, file)
                    .context("Failed to decrypt GDrive credentials file")?;
            Ok(Some(credentials))
        }
        Err(BackendApiError {
            kind: BackendErrorKind::NotFound,
            ..
        }) => Ok(None),
        Err(e) => Err(e).context("Failed to fetch file")?,
    }
}

pub(crate) async fn persist_gvfs_root(
    rng: &mut impl Crng,
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    vfs_master_key: &AesMasterKey,
    gvfs_root: &GvfsRoot,
) -> anyhow::Result<()> {
    let file_id = VfsFileId::new(SINGLETON_DIRECTORY, GVFS_ROOT_FILENAME);
    let file =
        persister::encrypt_json(rng, vfs_master_key, file_id, &gvfs_root);

    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    backend_api
        .upsert_file(&file.id, file.data.into(), token)
        .await
        .context("Could not upsert file")?;

    Ok(())
}

pub(crate) async fn read_gvfs_root(
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    vfs_master_key: &AesMasterKey,
) -> anyhow::Result<Option<GvfsRoot>> {
    let file_id = VfsFileId::new(SINGLETON_DIRECTORY, GVFS_ROOT_FILENAME);
    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    let maybe_gvfs_root = match backend_api.get_file(&file_id, token).await {
        Ok(data) => {
            let file = VfsFile::from_parts(file_id.clone(), data);
            let gvfs_root =
                persister::decrypt_json_file(vfs_master_key, &file_id, file)?;
            Some(gvfs_root)
        }
        Err(BackendApiError {
            kind: BackendErrorKind::NotFound,
            ..
        }) => None,
        Err(e) => return Err(e).context("Failed to fetch file"),
    };

    Ok(maybe_gvfs_root)
}

/// Checks whether a password-encrypted [`RootSeed`] exists in Google Drive.
/// Does not check if the backup is well-formed, matches the current seed, etc.
///
/// [`RootSeed`]: lexe_common::root_seed::RootSeed
#[inline]
pub(crate) async fn password_encrypted_root_seed_exists(
    google_vfs: &GoogleVfs,
) -> bool {
    // This fn barely does anything, but we want it close to the impl of
    // `persist_password_encrypted_root_seed` for ez inspection
    let file_id =
        VfsFileId::new(SINGLETON_DIRECTORY, vfs::PW_ENC_ROOT_SEED_FILENAME);
    google_vfs.file_exists(&file_id).await
}

/// Persists the given password-encrypted [`RootSeed`] to GDrive.
///
/// [`RootSeed`]: lexe_common::root_seed::RootSeed
pub(crate) async fn upsert_password_encrypted_root_seed(
    google_vfs: &GoogleVfs,
    encrypted_seed: Vec<u8>,
) -> anyhow::Result<()> {
    let file = VfsFile::new(
        SINGLETON_DIRECTORY,
        vfs::PW_ENC_ROOT_SEED_FILENAME,
        encrypted_seed,
    );
    // Upsert, not create, as the user may have rotated their password
    google_vfs
        .upsert_file(&file.id, file.data.into())
        .await
        .context("Failed to create root seed file")?;
    Ok(())
}

/// Read the [`ApprovedVersions`] list from backend storage, if it exists.
// XXX(max): For real protection, this *must* read from 3rd party VSS rather
// than the Lexe DB.
pub(crate) async fn read_approved_versions(
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    vfs_master_key: &AesMasterKey,
) -> anyhow::Result<Option<ApprovedVersions>> {
    let file_id = VfsFileId::new(SINGLETON_DIRECTORY, "approved_versions");
    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    match backend_api.get_file(&file_id, token).await {
        Ok(data) => {
            let file = VfsFile::from_parts(file_id.clone(), data);
            let approved_versions =
                persister::decrypt_json_file(vfs_master_key, &file_id, file)?;
            Ok(Some(approved_versions))
        }
        Err(BackendApiError {
            kind: BackendErrorKind::NotFound,
            ..
        }) => Ok(None),
        Err(e) => Err(e).context("Failed to fetch file"),
    }
}

/// Persists the given [`ApprovedVersions`] to backend storage.
// XXX(max): For real protection, this *must* persist to 3rd party VSS rather
// than the Lexe DB.
pub(crate) async fn persist_approved_versions(
    rng: &mut impl Crng,
    backend_api: &NodeBackendClient,
    authenticator: &BearerAuthenticator,
    vfs_master_key: &AesMasterKey,
    approved_versions: &ApprovedVersions,
) -> anyhow::Result<()> {
    let file_id = VfsFileId::new(SINGLETON_DIRECTORY, "approved_versions");
    // While encrypting this isn't totally necessary, it's a good safeguard in
    // case a user's GDrive gets compromised and the attacker wants to force the
    // user to approve an old (vulnerable) version. Adding this layer of
    // encryption prevents the attacker from writing their own ApprovedVersions
    // if they don't have access to the user's root seed.
    let file = persister::encrypt_json(
        rng,
        vfs_master_key,
        file_id,
        approved_versions,
    );

    let token = authenticator
        .get_token(backend_api, SystemTime::now(), LexeScope::All)
        .await
        .context("Could not get auth token")?;

    backend_api
        .upsert_file(&file.id, file.data.into(), token)
        .await
        .context("Failed to upsert approved versions file")?;

    Ok(())
}

impl NodePersister {
    /// Initialize a [`NodePersister`].
    pub(crate) fn new(
        backend_api: Arc<NodeBackendClient>,
        authenticator: Arc<BearerAuthenticator>,
        vfs_master_key: Arc<AesMasterKey>,
        channel_monitor_persister_tx: mpsc::Sender<
            ChannelMonitorPersisterCommand,
        >,
        backup_txs: Vec<mpsc::Sender<BackupCommand>>,
        eph_tasks_tx: mpsc::Sender<LxTask<()>>,
        shutdown: NotifyOnce,
    ) -> Self {
        Self {
            backend_api,
            authenticator,
            vfs_master_key,
            channel_monitor_persister_tx,
            backup_txs,
            eph_tasks_tx,
            archived_channel_alias_guard: ArchivedChannelAliasGuard::new(),
            shutdown,
        }
    }

    pub(crate) async fn get_token(
        &self,
    ) -> Result<BearerAuthToken, BackendApiError> {
        self.authenticator
            .get_token(&*self.backend_api, SystemTime::now(), LexeScope::All)
            .await
    }

    /// Mint a long-lived [`LexeScope::GatewayProxy`] token.
    pub(crate) async fn mint_long_lived_gateway_proxy_token(
        &self,
    ) -> Result<BearerAuthToken, BackendApiError> {
        self.authenticator
            .mint_long_lived_gateway_proxy_token(
                &*self.backend_api,
                SystemTime::now(),
            )
            .await
    }

    /// Get a reference to the underlying [`NodeBackendClient`].
    pub(crate) fn backend_api(&self) -> &NodeBackendClient {
        self.backend_api.as_ref()
    }

    /// Get a reference to the underlying [`BearerAuthenticator`].
    pub(crate) fn authenticator(&self) -> &BearerAuthenticator {
        self.authenticator.as_ref()
    }

    /// Get a reference to the underlying [`AesMasterKey`].
    pub(crate) fn vfs_master_key(&self) -> &AesMasterKey {
        self.vfs_master_key.as_ref()
    }

    pub(crate) async fn read_scids(&self) -> anyhow::Result<Vec<Scid>> {
        debug!("Fetching scids");
        let token = self.get_token().await?;
        self.backend_api
            .get_scids(token)
            .await
            .map(|Scids { scids }| scids)
            .context("Could not fetch scids")
    }

    /// Read the user's active HBA.
    pub(crate) async fn read_human_bitcoin_address(
        &self,
    ) -> anyhow::Result<GetHumanBitcoinAddressResponse> {
        let token = self.get_token().await?;
        self.backend_api
            .get_human_bitcoin_address(token)
            .await
            .context("Could not fetch HBA")
    }

    /// Read all of the user's NWC clients from the DB, still encrypted.
    pub(crate) async fn read_db_nwc_clients(
        &self,
    ) -> anyhow::Result<Vec<DbNwcClient>> {
        let token = self.get_token().await?;
        let params = GetNwcClients {
            client_nostr_pk: None,
        };
        self.backend_api
            .get_nwc_clients(params, token)
            .await
            .map(|resp| resp.nwc_clients)
            .context("Failed to fetch NWC clients")
    }

    /// Upsert an encrypted NWC client into the DB.
    pub(crate) async fn persist_nwc_client(
        &self,
        fields: DbNwcClientFields,
    ) -> anyhow::Result<DbNwcClient> {
        let token = self.get_token().await?;
        self.backend_api
            .upsert_nwc_client(fields, token)
            .await
            .context("Failed to upsert NWC client")
    }

    /// Delete an NWC client from the DB. Deleting a missing client succeeds,
    /// so retrying a delete whose response was lost succeeds too.
    pub(crate) async fn delete_nwc_client(
        &self,
        client_nostr_pk: NostrPk,
    ) -> anyhow::Result<()> {
        let token = self.get_token().await?;
        let req = NostrPkStruct {
            nostr_pk: client_nostr_pk,
        };
        match self.backend_api.delete_nwc_client(req, token).await {
            Ok(Empty {})
            | Err(BackendApiError {
                kind: BackendErrorKind::NotFound,
                ..
            }) => Ok(()),
            Err(e) => Err(e).context("Failed to delete NWC client"),
        }
    }

    /// Read the wallet changeset, if it exists.
    pub(crate) async fn read_wallet_changeset(
        &self,
    ) -> anyhow::Result<Option<ChangeSet>> {
        self.read_wallet_changeset_inner(vfs::WALLET_CHANGESET_V2_FILENAME)
            .await
    }

    /// Read the <= node-v0.9.1 legacy wallet changeset, if it exists.
    pub(crate) async fn read_wallet_changeset_legacy(
        &self,
    ) -> anyhow::Result<Option<ChangeSet>> {
        self.read_wallet_changeset_inner(vfs::WALLET_CHANGESET_LEGACY_FILENAME)
            .await
    }

    async fn read_wallet_changeset_inner(
        &self,
        filename: &'static str,
    ) -> anyhow::Result<Option<ChangeSet>> {
        let file_id = VfsFileId::new(SINGLETON_DIRECTORY, filename);

        let maybe_changeset =
            self.read_bytes(&file_id).await?.and_then(|bytes| {
                match serde_json::from_slice::<ChangeSet>(&bytes) {
                    Ok(changeset) => Some(changeset),
                    Err(e) => {
                        // If deserialization fails, just proceed with an empty
                        // wallet, since the data will just be `full_sync`'d.
                        // TODO(max): Ideally we log the JSON structure here for
                        // debugging, but we need to preserve privacy.
                        // let changeset_json =
                        //     String::from_utf8_lossy(&changeset_bytes);
                        error!(
                            // %changeset_json,
                            "Failed to deserialize wallet changeset!! \
                             Proceeding with empty wallet: {e:#}"
                        );
                        None
                    }
                }
            });

        Ok(maybe_changeset)
    }

    pub(crate) async fn read_new_payments(
        &self,
        req: GetNewPayments,
    ) -> anyhow::Result<Vec<BasicPaymentV1>> {
        let token = self.get_token().await?;

        // NOTE: This fn is used in the app->node handler for /app/payments/new,
        // so the node->backend client code must remain until all app and
        // sdk-sidecar clients have been updated.
        #[allow(deprecated)]
        let db_payments = self
            .backend_api
            .get_new_payments(req, token.clone())
            .await
            .context("Could not fetch `DbPaymentV1`s")?
            .payments;

        // Fetch corresponding metadata
        let ids = db_payments
            .iter()
            .filter_map(|p| PaymentId::from_str(&p.id).ok())
            .collect::<Vec<PaymentId>>();
        let mut metadatas = self
            .backend_api
            .get_payment_metadata_by_ids(VecPaymentId { ids }, token)
            .await
            .context("Could not fetch payment metadata")?
            .metadatas
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect::<HashMap<String, DbPaymentMetadata>>();

        // Decrypt payments with their metadata
        db_payments
            .into_iter()
            .map(|p| {
                let created_at = p.created_at;
                let metadata = metadatas.remove(&p.id);
                let db_payment = DbPaymentV2::from_v1(p, created_at);
                payments::encryption::decrypt_pwm(
                    &self.vfs_master_key,
                    db_payment,
                    metadata,
                )
                .context("Could not decrypt payment")
            })
            .map(|res| {
                res.and_then(|pwm| {
                    PaymentV1::try_from(pwm)
                        .context("Failed to convert payment to v1")
                        .map(BasicPaymentV1::from)
                })
            })
            .collect::<anyhow::Result<Vec<BasicPaymentV1>>>()
    }

    pub(crate) async fn read_payment_by_id(
        &self,
        id: PaymentId,
    ) -> anyhow::Result<Option<BasicPaymentV2>> {
        let token = self.get_token().await?;

        let req = PaymentIdStruct { id };
        let (payment_result, metadata_result) = tokio::join!(
            self.backend_api.get_payment_by_id(req, token.clone()),
            self.backend_api.get_payment_metadata_by_id(req, token),
        );

        let maybe_payment = payment_result
            .context("Could not fetch payment")?
            .maybe_payment;
        let maybe_metadata = metadata_result
            .context("Could not fetch metadata")?
            .maybe_metadata;

        let maybe_basic_payment = maybe_payment
            .map(|db_payment| {
                let created_at = TimestampMs::try_from(db_payment.created_at)
                    .context("Invalid created_at timestamp")?;
                let updated_at = TimestampMs::try_from(db_payment.updated_at)
                    .context("Invalid updated_at timestamp")?;
                let pwm = payments::encryption::decrypt_pwm(
                    &self.vfs_master_key,
                    db_payment,
                    maybe_metadata,
                )
                .context("Could not decrypt payment")?;
                ensure!(
                    pwm.payment.id() == id,
                    "ID of returned payment doesn't match requested ID",
                );
                let basic_payment =
                    pwm.into_basic_payment(created_at, updated_at);
                Ok::<_, anyhow::Error>(basic_payment)
            })
            .transpose()?;

        Ok(maybe_basic_payment)
    }

    /// Fetch a page of Lightning payments for NWC's `list_transactions`, and
    /// the number matching `req` across all pages.
    pub(crate) async fn read_nwc_payments(
        &self,
        req: &NwcListPayments,
    ) -> anyhow::Result<(Vec<PaymentWithMetadata>, u32)> {
        let token = self.get_token().await?;
        let NwcListPaymentsResponse {
            payments: db_payments,
            total_count,
        } = self
            .backend_api
            .nwc_list_payments(req, token)
            .await
            .context("Could not fetch NWC payments")?;
        let num_payments = db_payments.len();
        let limit = req.limit;
        ensure!(
            num_payments <= usize::from(limit),
            "Got {num_payments} payments, over the limit of {limit}",
        );

        // Fetch corresponding metadata
        let ids = db_payments
            .iter()
            .map(|p| PaymentId::from_str(&p.id))
            .collect::<Result<Vec<_>, _>>()
            .context("Invalid payment id")?;
        let unique_ids = ids.iter().collect::<HashSet<_>>();
        ensure!(unique_ids.len() == ids.len(), "Got duplicate payments");
        let mut metadatas = self
            .get_payment_metadatas_by_ids(ids)
            .await?
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect::<HashMap<_, _>>();

        // Decrypt, ensuring each payment matches the query
        let in_range = |created_at: TimestampMs| {
            req.created_from.is_none_or(|from| from <= created_at)
                && req.created_until.is_none_or(|until| created_at <= until)
        };
        let matches = |payment: &PaymentV2| {
            req.direction.is_none_or(|d| payment.direction() == d)
                && req.status.is_none_or(|s| payment.status() == s)
                && payment.created_at().is_none_or(in_range)
        };
        let pwms = db_payments
            .into_iter()
            .map(|p| {
                let metadata = metadatas.remove(&p.id);
                let pwm = self.decrypt_payment_with_metadata(p, metadata)?;
                let id = pwm.payment.id();
                ensure!(
                    matches(&pwm.payment),
                    "Payment {id} doesn't match the query",
                );
                Ok(pwm)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        // Newest first. Ties are ordered by the DB's `id` collation, so only
        // `created_at` is checked.
        let newest_first = pwms.is_sorted_by(|a, b| {
            a.payment.created_at() >= b.payment.created_at()
        });
        ensure!(newest_first, "Payments aren't newest first");

        Ok((pwms, total_count))
    }

    pub(crate) async fn read_payments_by_ids(
        &self,
        ids: Vec<PaymentId>,
    ) -> anyhow::Result<Vec<BasicPaymentV2>> {
        let token = self.get_token().await?;

        let mut req = VecPaymentId { ids };
        let db_payments = self
            .backend_api
            .get_payments_by_ids(&req, token)
            .await
            .context("Could not fetch payments")?
            .payments;
        req.ids.sort_unstable();

        let payments = db_payments
            .into_iter()
            .map(|payment| {
                let created_at = TimestampMs::try_from(payment.created_at)
                    .context("Invalid created_at timestamp")?;
                let updated_at = TimestampMs::try_from(payment.updated_at)
                    .context("Invalid updated_at timestamp")?;
                let pwm = payments::encryption::decrypt_pwm(
                    &self.vfs_master_key,
                    payment,
                    None,
                )
                .context("Could not decrypt payment")?;
                ensure!(
                    req.ids.binary_search(&pwm.payment.id()).is_ok(),
                    "ID of returned payment wasn't requested",
                );
                let basic_payment =
                    pwm.into_basic_payment(created_at, updated_at);
                Ok::<_, anyhow::Error>(basic_payment)
            })
            .collect::<anyhow::Result<Vec<BasicPaymentV2>>>()?;

        Ok(payments)
    }
}

#[async_trait]
impl Vfs for NodePersister {
    async fn get_file(
        &self,
        file_id: &VfsFileId,
    ) -> Result<Option<VfsFile>, BackendApiError> {
        let token = self.get_token().await?;
        match self.backend_api.get_file(file_id, token).await {
            Ok(data) => Ok(Some(VfsFile::from_parts(file_id.clone(), data))),
            Err(BackendApiError {
                kind: BackendErrorKind::NotFound,
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn upsert_file(
        &self,
        file_id: &VfsFileId,
        data: bytes::Bytes,
        retries: Retries,
    ) -> Result<Empty, BackendApiError> {
        let token = self.get_token().await?;
        self.backend_api
            .upsert_file_with_retries(file_id, data, token, retries)
            .await
    }

    async fn delete_file(
        &self,
        file_id: &VfsFileId,
    ) -> Result<Empty, BackendApiError> {
        let token = self.get_token().await?;
        self.backend_api.delete_file(file_id, token).await
    }

    async fn upsert_or_delete_file_batch(
        &self,
        req: UpsertOrDeleteFileBatchRequest,
    ) -> Result<Empty, BackendApiError> {
        let token = self.get_token().await?;
        self.backend_api
            .upsert_or_delete_file_batch(req, token)
            .await
    }

    async fn list_directory(
        &self,
        dir: &VfsDirectory,
    ) -> Result<VfsDirectoryList, BackendApiError> {
        let token = self.get_token().await?;
        self.backend_api.list_directory(dir, token).await
    }

    #[inline]
    fn encrypt_ldk_writeable<W: Writeable>(
        &self,
        file_id: VfsFileId,
        writeable: &W,
    ) -> VfsFile {
        let mut rng = SysRng::new();
        persister::encrypt_ldk_writeable(
            &mut rng,
            &self.vfs_master_key,
            file_id,
            writeable,
        )
    }

    #[inline]
    fn encrypt_json<T: Serialize>(
        &self,
        file_id: VfsFileId,
        value: &T,
    ) -> VfsFile {
        let mut rng = SysRng::new();
        persister::encrypt_json(&mut rng, &self.vfs_master_key, file_id, value)
    }

    #[inline]
    fn encrypt_bytes(
        &self,
        file_id: VfsFileId,
        plaintext_bytes: &[u8],
    ) -> VfsFile {
        let mut rng = SysRng::new();
        persister::encrypt_bytes(
            &mut rng,
            &self.vfs_master_key,
            file_id,
            plaintext_bytes,
        )
    }

    #[inline]
    fn decrypt_file(
        &self,
        expected_file_id: &VfsFileId,
        file: VfsFile,
    ) -> anyhow::Result<Vec<u8>> {
        persister::decrypt_file(&self.vfs_master_key, expected_file_id, file)
    }
}

#[async_trait]
impl LightningPersisterMethods for NodePersister {
    /// NOTE: See module docs for info on how manager/monitor persist works.
    async fn persist_manager<CM: Writeable + Send + Sync>(
        &self,
        channel_manager: &CM,
    ) -> anyhow::Result<()> {
        debug!("Persisting channel manager");

        let file_id =
            VfsFileId::new(SINGLETON_DIRECTORY, vfs::CHANNEL_MANAGER_FILENAME);
        let retries = Retries::IMPORTANT_PERSISTS;

        let file = self.encrypt_ldk_writeable(file_id, channel_manager);

        self.queue_backup(&file)?;

        // Persist to Lexe VFS
        // XXX(max): Channel manager should be persisted to multiple VSS stores.
        self.persist_file(file, retries)
            .await
            .context("Failed to persist channel manager")
    }

    /// NOTE: See module docs for info on how manager/monitor persist works.
    async fn persist_channel_monitor<PS: LexePersister>(
        &self,
        chain_monitor: &LexeChainMonitorType<PS>,
        monitor_name: &LxMonitorName,
    ) -> anyhow::Result<()> {
        let file = {
            let locked_monitor = channel_monitor::lock_monitor_to_persist(
                chain_monitor,
                &self.archived_channel_alias_guard,
                monitor_name,
            )?;
            let filename = monitor_name.to_string();
            let file_id = VfsFileId::new(vfs::CHANNEL_MONITORS_DIR, filename);
            let file = self.encrypt_ldk_writeable(file_id, &*locked_monitor);

            // LDK takes the monitor-set write lock during archival, so queue
            // this backup before releasing our read lock.
            self.queue_backup(&file)?;
            file
        };

        // Persist to Lexe VFS
        // XXX(max): Channel monitor should be persisted to multiple VSS stores.
        let retries = Retries::IMPORTANT_PERSISTS;
        self.persist_file(file, retries)
            .await
            .context("Failed to persist channel monitor")
    }

    fn archived_channel_alias_guard(&self) -> &ArchivedChannelAliasGuard {
        &self.archived_channel_alias_guard
    }

    fn queue_backup(&self, file: &VfsFile) -> anyhow::Result<()> {
        for tx in &self.backup_txs {
            tx.try_send(BackupCommand::Persist(file.clone()))
                .context("Could not queue backup")?;
        }
        Ok(())
    }
}

#[async_trait]
impl PaymentsPersisterMethods for NodePersister {
    async fn read_wallet_changeset_legacy(
        &self,
    ) -> anyhow::Result<Option<ChangeSet>> {
        NodePersister::read_wallet_changeset_legacy(self).await
    }

    async fn get_pending_payments(&self) -> anyhow::Result<Vec<PaymentV2>> {
        let token = self.get_token().await?;

        let db_payments = self
            .backend_api
            .get_pending_payments(token)
            .await
            .context("Could not fetch pending `DbPaymentV2`s")?
            .payments;

        db_payments
            .into_iter()
            .map(|p| {
                payments::encryption::decrypt_payment(&self.vfs_master_key, p)
            })
            .collect()
    }

    async fn get_failed_onchain_payments(
        &self,
    ) -> anyhow::Result<Vec<PaymentV2>> {
        let token = self.get_token().await?;

        let db_payments = self
            .backend_api
            .get_failed_onchain_payments(token)
            .await
            .context("Could not fetch failed onchain payment `DbPaymentV2`s")?
            .payments;

        db_payments
            .into_iter()
            .map(|p| {
                payments::encryption::decrypt_payment(&self.vfs_master_key, p)
            })
            .collect()
    }

    async fn get_payment_by_id(
        &self,
        id: PaymentId,
    ) -> anyhow::Result<Option<PaymentV2>> {
        let token = self.get_token().await?;
        let req = PaymentIdStruct { id };

        let maybe_db_payment = self
            .backend_api
            .get_payment_by_id(req, token)
            .await
            .context("Could not fetch payment")?
            .maybe_payment;

        let maybe_payment = maybe_db_payment
            .map(|p| {
                payments::encryption::decrypt_payment(&self.vfs_master_key, p)
            })
            .transpose()
            .context("Could not decrypt payment")?;

        if let Some(ref payment) = maybe_payment {
            ensure!(payment.id() == id, "ID of returned payment doesn't match");
        }

        Ok(maybe_payment)
    }

    async fn get_payment_metadata_by_id(
        &self,
        id: PaymentId,
    ) -> anyhow::Result<Option<PaymentMetadata>> {
        let token = self.get_token().await?;
        let req = PaymentIdStruct { id };

        let maybe_db_metadata = self
            .backend_api
            .get_payment_metadata_by_id(req, token)
            .await
            .context("Could not fetch payment metadata")?
            .maybe_metadata;

        let maybe_metadata = maybe_db_metadata
            .map(|db_meta| {
                payments::encryption::decrypt_metadata(
                    &self.vfs_master_key,
                    db_meta,
                )
            })
            .transpose()?;

        if let Some(ref metadata) = maybe_metadata {
            ensure!(metadata.id == id, "ID of returned metadata doesn't match");
        }

        Ok(maybe_metadata)
    }

    async fn upsert_payment(
        &self,
        checked: CheckedPayment,
        budget: Option<(ClientPk, Budget)>,
    ) -> anyhow::Result<(PersistedPayment, Option<PersistedBudget>)> {
        let mut rng = SysRng::new();

        let mut pwm = checked.0;
        let now = TimestampMs::now();

        // Ensure the payment's created_at field is set before persisting,
        // since it may be None if this is the payment's first persist.
        let created_at = pwm.payment.set_created_at_idempotent(now);
        let updated_at = now;

        let (db_payment, db_metadata) = payments::encryption::encrypt_pwm(
            &mut rng,
            &self.vfs_master_key,
            &pwm.payment,
            Some(&pwm.metadata),
            created_at,
            updated_at,
        )
        .context("Failed to encrypt payment")?;
        let token = self.get_token().await?;

        let files = budget
            .iter()
            .map(|(client_pk, budget)| {
                ClientBudgets::encrypt(self, *client_pk, budget)
            })
            .collect();
        let req = UpsertPaymentWithMetadataRequest {
            payment: db_payment,
            metadata: db_metadata,
            files,
        };
        self.backend_api
            .upsert_payment_with_metadata(req, token)
            .await
            .context("upsert_payment_with_metadata")?;

        let persisted_budget = budget
            .map(|(client_pk, budget)| PersistedBudget { budget, client_pk });
        Ok((PersistedPayment { pwm }, persisted_budget))
    }

    async fn upsert_payment_batch(
        &self,
        mut checked_batch: Vec<CheckedPayment>,
        budgets: HashMap<ClientPk, Budget>,
    ) -> anyhow::Result<(Vec<PersistedPayment>, Vec<PersistedBudget>)> {
        if checked_batch.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }

        let mut rng = SysRng::new();
        let now = TimestampMs::now();
        let updated_at = now;

        let mut db_pwms = Vec::with_capacity(checked_batch.len());
        for CheckedPayment(pwm) in checked_batch.iter_mut() {
            // Ensure the payment's created_at field is set,
            // as it may be None if this is the payment's first persist.
            let created_at = pwm.payment.set_created_at_idempotent(now);

            let (db_payment, db_metadata) = payments::encryption::encrypt_pwm(
                &mut rng,
                &self.vfs_master_key,
                &pwm.payment,
                Some(&pwm.metadata),
                created_at,
                updated_at,
            )
            .context("Failed to encrypt payment")?;

            db_pwms.push(DbPaymentWithMetadata {
                payment: db_payment,
                metadata: db_metadata,
            });
        }

        let files = budgets
            .iter()
            .map(|(client_pk, budget)| {
                ClientBudgets::encrypt(self, *client_pk, budget)
            })
            .collect();
        let req = UpsertPaymentWithMetadataBatchRequest {
            payments: db_pwms,
            files,
        };
        let token = self.get_token().await?;

        self.backend_api
            .upsert_payment_with_metadata_batch(req, token)
            .await
            .context("upsert_payment_with_metadata_batch failed")?;

        let persisted_batch = checked_batch
            .into_iter()
            .map(|CheckedPayment(pwm)| PersistedPayment { pwm })
            .collect::<Vec<PersistedPayment>>();

        let persisted_budgets = budgets
            .into_iter()
            .map(|(client_pk, budget)| PersistedBudget { budget, client_pk })
            .collect();
        Ok((persisted_batch, persisted_budgets))
    }

    async fn get_updated_payments(
        &self,
        req: GetUpdatedPayments,
    ) -> anyhow::Result<Vec<DbPaymentV2>> {
        let token = self.get_token().await?;
        Ok(self
            .backend_api
            .get_updated_payments(req, token)
            .await
            .context("Could not fetch updated payments")?
            .payments)
    }

    async fn get_updated_payment_metadata(
        &self,
        req: GetUpdatedPaymentMetadata,
    ) -> anyhow::Result<Vec<DbPaymentMetadata>> {
        let token = self.get_token().await?;
        Ok(self
            .backend_api
            .get_updated_payment_metadata(req, token)
            .await
            .context("Could not fetch updated metadata")?
            .metadatas)
    }

    async fn get_payments_by_ids(
        &self,
        ids: Vec<PaymentId>,
    ) -> anyhow::Result<Vec<DbPaymentV2>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let token = &self.get_token().await?;
        persister::fetch_by_ids_chunked(ids, move |ids| async move {
            let mut req = VecPaymentId { ids };
            let resp = self
                .backend_api
                .get_payments_by_ids(&req, token.clone())
                .await
                .context("Could not fetch payments by IDs")?;
            req.ids.sort_unstable();
            for payment in &resp.payments {
                let id = PaymentId::from_str(&payment.id)
                    .context("Invalid payment id")?;
                ensure!(
                    req.ids.binary_search(&id).is_ok(),
                    "ID of returned payment wasn't requested",
                );
            }
            Ok(resp.payments)
        })
        .await
    }

    async fn get_payment_metadatas_by_ids(
        &self,
        ids: Vec<PaymentId>,
    ) -> anyhow::Result<Vec<DbPaymentMetadata>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let token = &self.get_token().await?;
        persister::fetch_by_ids_chunked(ids, move |ids| async move {
            let req = VecPaymentId { ids };
            let resp = self
                .backend_api
                .get_payment_metadata_by_ids(req, token.clone())
                .await
                .context("Could not fetch metadata by IDs")?;
            Ok(resp.metadatas)
        })
        .await
    }

    fn decrypt_payment_with_metadata(
        &self,
        db_payment: DbPaymentV2,
        db_metadata: Option<DbPaymentMetadata>,
    ) -> anyhow::Result<PaymentWithMetadata> {
        payments::encryption::decrypt_pwm(
            &self.vfs_master_key,
            db_payment,
            db_metadata,
        )
    }

    fn decrypt_metadata(
        &self,
        db_metadata: DbPaymentMetadata,
    ) -> anyhow::Result<PaymentMetadata> {
        payments::encryption::decrypt_metadata(
            &self.vfs_master_key,
            db_metadata,
        )
    }

    async fn upsert_payments(
        &self,
        payments: Vec<DbPaymentV2>,
    ) -> anyhow::Result<()> {
        if payments.is_empty() {
            return Ok(());
        }
        let token = self.get_token().await?;
        let batch = VecDbPaymentV2 { payments };
        self.backend_api
            .upsert_payment_batch(batch, token)
            .await
            .context("upsert_payment_batch failed")?;
        Ok(())
    }

    async fn upsert_payment_metadatas(
        &self,
        metadatas: Vec<DbPaymentMetadata>,
    ) -> anyhow::Result<()> {
        if metadatas.is_empty() {
            return Ok(());
        }
        let token = self.get_token().await?;
        let batch = VecDbPaymentMetadata { metadatas };
        self.backend_api
            .upsert_payment_metadata_batch(batch, token)
            .await
            .context("upsert_payment_metadata_batch failed")?;
        Ok(())
    }

    fn encrypt_pwm(
        &self,
        rng: &mut SysRng,
        payment: &PaymentV2,
        metadata: Option<&PaymentMetadata>,
        created_at: TimestampMs,
        updated_at: TimestampMs,
    ) -> anyhow::Result<(DbPaymentV2, Option<DbPaymentMetadata>)> {
        payments::encryption::encrypt_pwm(
            rng,
            &self.vfs_master_key,
            payment,
            metadata,
            created_at,
            updated_at,
        )
    }
}

/// NOTE: See module docs for info on how manager/monitor persist works.
impl Persist<SignerType> for NodePersister {
    fn persist_new_channel(
        &self,
        name: MonitorName,
        monitor: &ChannelMonitorType,
    ) -> ChannelMonitorUpdateStatus {
        let update = None;
        channel_monitor::queue_monitor_persist(
            &self.channel_monitor_persister_tx,
            &self.shutdown,
            CHANNEL_MONITOR_PERSISTER_BACKLOG_WARN_THRESHOLD,
            &self.archived_channel_alias_guard,
            ChannelMonitorUpdateKind::New,
            name,
            update,
            monitor,
        )
    }

    fn update_persisted_channel(
        &self,
        name: MonitorName,
        // TODO: We may want to use the id inside for rollback protection
        update: Option<&ChannelMonitorUpdate>,
        monitor: &ChannelMonitorType,
    ) -> ChannelMonitorUpdateStatus {
        channel_monitor::queue_monitor_persist(
            &self.channel_monitor_persister_tx,
            &self.shutdown,
            CHANNEL_MONITOR_PERSISTER_BACKLOG_WARN_THRESHOLD,
            &self.archived_channel_alias_guard,
            ChannelMonitorUpdateKind::Updated,
            name,
            update,
            monitor,
        )
    }

    fn archive_persisted_channel(&self, name: MonitorName) {
        let monitor_name = LxMonitorName::from(name);
        self.archived_channel_alias_guard
            .insert_archived(monitor_name.channel_id());
        let backend_api = self.backend_api.clone();
        let authenticator = self.authenticator.clone();
        let vfs_master_key = self.vfs_master_key.clone();

        // Reserve before spawning so backup shutdown waits for this archive
        // while its primary reads/writes are still in flight.
        let archive_permits = match self
            .backup_txs
            .iter()
            .map(|tx| tx.clone().try_reserve_owned())
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(permits) => permits,
            Err(e) => {
                error!("Could not queue archive, shutting down: {e}");
                self.shutdown.send();
                return;
            }
        };

        // LDK suggests that instead of deleting the monitor,
        // we should archive the monitor to hedge against data loss.
        let try_archive_fut = async move {
            let filename = monitor_name.to_string();
            info!(monitor = filename, "Archiving channel monitor");

            let source_file_id =
                VfsFileId::new(vfs::CHANNEL_MONITORS_DIR, filename.clone());
            let archive_file_id =
                VfsFileId::new(vfs::CHANNEL_MONITORS_ARCHIVE_DIR, filename);

            // 1) Read and decrypt the monitor from the regular monitors dir.
            // We need to decrypt since the ciphertext is bound to its path,
            // but we can avoid a needless deserialization + reserialization.
            let token = authenticator
                .get_token(&*backend_api, SystemTime::now(), LexeScope::All)
                .await
                .context("Could not get auth token")?;
            let data = backend_api
                .get_file(&source_file_id, token.clone())
                .await
                .context("Couldn't read source monitor")?;
            let source_file = VfsFile::from_parts(source_file_id.clone(), data);
            let source_plaintext = Secret::new(
                persister::decrypt_file(
                    &vfs_master_key,
                    &source_file_id,
                    source_file,
                )
                .context("Couldn't decrypt source monitor")?,
            );

            // 2) Reencrypt the monitor for the monitor archive namespace.
            let mut rng = SysRng::new();
            let archive_file = persister::encrypt_bytes(
                &mut rng,
                &vfs_master_key,
                archive_file_id,
                source_plaintext.expose_secret(),
            );

            // 3) Persist the primary archive, then queue backups.
            backend_api
                .upsert_file_with_retries(
                    &archive_file.id,
                    archive_file.data.clone().into(),
                    token.clone(),
                    Retries::IMPORTANT_PERSISTS,
                )
                .await
                .context("Failed to upsert archive file")?;

            for permit in archive_permits {
                permit.send(BackupCommand::Archive {
                    source_file_id: source_file_id.clone(),
                    archive_file: archive_file.clone(),
                });
            }

            // 4) Finally, delete the monitor at the regular namespace.
            let token = authenticator
                .get_token(&*backend_api, SystemTime::now(), LexeScope::All)
                .await
                .context("Could not get auth token")?;
            backend_api
                .delete_file(&source_file_id, token)
                .await
                .context("Couldn't delete archived channel monitor")?;

            anyhow::Ok(())
        };
        let archive_fut = try_archive_fut.map(|result| match result {
            Ok(()) => info!("Success: archived channel monitor"),
            Err(e) => warn!("Couldn't archive monitor: {e:#}"),
        });

        const SPAN_NAME: &str = "(chan-monitor-archiver)";
        let task = LxTask::spawn_with_span(
            SPAN_NAME,
            info_span!(SPAN_NAME, %monitor_name),
            archive_fut,
        );
        let _ = self.eph_tasks_tx.try_send(task);
    }
}
