use std::{
    collections::{BTreeSet, HashMap},
    num::NonZeroU8,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, anyhow, bail, ensure};
use bitcoin::secp256k1;
use bytes::Bytes;
use futures::future;
use lexe_api::{
    budget::{BitcoinBudgetInfo, CalendarUnit, ClientPk, models::BudgetInfo},
    models::nwc::{
        DbNwcClient, DbNwcClientFields, NostrPk, NwcAuthState, NwcClientInfo,
        UpdateNwcClientRequest,
        nip47::{
            NwcBudget, NwcBudgetRenewalPeriod, NwcExtension, NwcMethod,
            NwcNotificationType, NwcTransaction, NwcTransactionState,
            NwcTransactionType,
        },
    },
    revocable_clients::{
        RevocableClient, RevocableClients,
        scopes::{ClientPermissions, Permission},
    },
    types::{
        invoice::Invoice,
        payments::{PaymentDirection, PaymentStatus},
    },
};
use lexe_byte_array::ByteArray;
use lexe_common::{
    constants, env::DeployEnv, root_seed::RootSeed, secp256k1_ctx::SECP256K1,
    time::TimestampMs,
};
use lexe_crypto::{
    aes::AesMasterKey,
    hkdf,
    rng::{Crng, SysRng},
};
use lexe_ln::payments::PaymentWithMetadata;
use lexe_std::array;
use lexe_tokio::task::LxTask;
use nostr::nips::{nip04, nip44};
use secrecy::{ExposeSecret, Zeroize};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::{error, warn};

use crate::{client::NodeRelayClient, persister::NodePersister};

const NWC_AAD_PREFIX: &[u8] = b"NWC client";

/// Relay URLs advertised in NWC connection strings.
const DEV_RELAY: &str = "wss://relay.dev.lexe.app";
const STAGING_RELAY: &str = "wss://relay.staging.lexe.app";
const PROD_RELAY: &str = "wss://relay.lexe.app";

/// Returns the relay URL for the given deploy environment.
pub fn relay_url(deploy_env: DeployEnv) -> &'static str {
    match deploy_env {
        DeployEnv::Dev => DEV_RELAY,
        DeployEnv::Staging => STAGING_RELAY,
        DeployEnv::Prod => PROD_RELAY,
    }
}

pub(crate) mod notifier;

/// Helpers to convert between our Nostr types and the `nostr` crate's types.
/// Lives here because `lexe-api-core` doesn't depend on the `nostr` crate.
pub(crate) mod convert {
    use super::*;

    pub fn to_nostr_pk(pk: &NostrPk) -> nostr::PublicKey {
        nostr::PublicKey::from_byte_array(pk.0)
    }

    #[cfg(test)]
    pub fn to_nostr_ts(ts: TimestampMs) -> nostr::Timestamp {
        nostr::Timestamp::from_secs(ts.to_secs())
    }

    pub fn try_from_nostr_ts(
        nostr_ts: nostr::Timestamp,
    ) -> Result<TimestampMs, lexe_common::time::Error> {
        TimestampMs::from_secs(nostr_ts.as_secs())
    }
}

/// How an NWC request's content, and so our response's, is encrypted.
///
/// NIP-04 is deprecated and weaker than NIP-44, e.g. its ciphertexts are
/// unauthenticated and unpadded, but many clients (e.g. Damus, Primal) only
/// speak NIP-04. It's still confidential, and the client's signature
/// authenticates its requests; see [`NwcClient::open_request`].
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum NwcEncryption {
    Nip04,
    Nip44,
}

impl NwcEncryption {
    /// The scheme a request declares in its `encryption` tag.
    ///
    /// NIP-47 says a request without one uses NIP-04, but some clients (e.g.
    /// Snort) send untagged NIP-44 requests. So we tell them apart by content:
    /// NIP-04 content ends in `?iv=` and its 16-byte IV's 24 base64 chars,
    /// while NIP-44 content is base64, which has no `?`.
    fn of_request(event: &nostr::Event) -> anyhow::Result<Self> {
        const NIP04_SUFFIX_LEN: usize = "?iv=".len() + 24;
        let content = event.content.as_bytes();
        let has_nip04_suffix = || {
            content
                .len()
                .checked_sub(NIP04_SUFFIX_LEN)
                .is_some_and(|start| content[start..].starts_with(b"?iv="))
        };

        let encryption = event
            .tags
            .find(nostr::TagKind::custom("encryption"))
            .and_then(nostr::Tag::content);
        match encryption {
            Some("nip04") => Ok(Self::Nip04),
            Some("nip44_v2") => Ok(Self::Nip44),
            Some(other) => Err(anyhow!("Unknown NWC encryption: {other}")),
            None if has_nip04_suffix() => Ok(Self::Nip04),
            None => Ok(Self::Nip44),
        }
    }

    /// The kind of our NWC-02 notifications encrypted with this scheme.
    fn notification_kind(self) -> nostr::Kind {
        match self {
            Self::Nip04 => nostr::Kind::WalletConnectNotification, // 23196
            // `nostr` 0.44 has no name for it
            Self::Nip44 => nostr::Kind::Custom(23197),
        }
    }
}

/// An NWC request, verified and decrypted by [`NwcClient::open_request`].
pub(crate) struct NwcRequest {
    /// The request event's id, which our response references.
    pub event_id: nostr::EventId,
    /// How the request is encrypted, and so how we encrypt our response.
    pub encryption: NwcEncryption,
    /// The decrypted [`NwcRequestPayload`] JSON.
    ///
    /// [`NwcRequestPayload`]: lexe_api::models::nwc::nip47::NwcRequestPayload
    pub json: String,
}

/// Derives each NWC client's wallet service keys from the client's pk, so we
/// never generate or store wallet service secrets.
///
/// `RootSeed` -- derive("nwc master key") --> `NwcMasterKey`
///            -- expand("wallet key", client_nostr_pk) --> wallet service key
// Like `AesMasterKey`, we store the extracted PRK.
pub(crate) struct NwcMasterKey(hkdf::Prk);

impl NwcMasterKey {
    const HKDF_SALT: [u8; 32] = array::pad(*b"LEXE-REALM::NwcMasterKey");

    pub(crate) fn from_root_seed(root_seed: &RootSeed) -> Self {
        let secret = root_seed.derive_nwc_master_secret();
        Self(hkdf::Prk::extract(&Self::HKDF_SALT, secret.expose_secret()))
    }

    /// Derive the wallet service keys for the NWC client with this pk.
    pub(crate) fn derive_keys(&self, client_nostr_pk: NostrPk) -> NwcKeys {
        let mut secret = [0u8; 32];
        let info = [b"wallet key".as_slice(), client_nostr_pk.as_slice()];
        self.0.expand(&info, &mut secret);
        let wallet_sk = secp256k1::SecretKey::from_slice(&secret)
            .expect("HKDF output should be a valid secp256k1 secret key");
        secret.zeroize();

        let wallet_keys =
            nostr::Keys::new_with_ctx(&SECP256K1, wallet_sk.into());
        NwcKeys {
            client_nostr_pk,
            wallet_keys,
        }
    }
}

/// NWC client's pubkey and the node's wallet keypair derived from it.
#[derive(Clone)]
pub(crate) struct NwcKeys {
    /// The NWC client app's Nostr pubkey.
    client_nostr_pk: NostrPk,
    /// The node's NWC wallet keypair for this client.
    wallet_keys: nostr::Keys,
}

impl NwcKeys {
    pub(crate) fn client_nostr_pk(&self) -> &NostrPk {
        &self.client_nostr_pk
    }

    pub(crate) fn wallet_nostr_pk(&self) -> &NostrPk {
        NostrPk::from_ref(self.wallet_keys.public_key.as_bytes())
    }
}

/// This user's NWC clients, read from the backend at startup. All NWC client
/// reads and writes go through here. The node is the clients' only writer, so
/// this cache is authoritative while the node runs.
///
/// Writes that change a client's info event also push it to the relay so
/// waiting clients (e.g. NWC-08) receive it immediately.
pub(crate) struct NwcClients {
    persister: Arc<NodePersister>,
    master_key: NwcMasterKey,
    relay_api: Option<Arc<NodeRelayClient>>,
    eph_tasks_tx: mpsc::Sender<LxTask<()>>,
    clients: tokio::sync::Mutex<HashMap<NostrPk, NwcClient>>,
}

impl NwcClients {
    /// Read and decrypt all clients, re-signing any stale info events.
    pub(crate) async fn load(
        persister: Arc<NodePersister>,
        master_key: NwcMasterKey,
        deploy_env: DeployEnv,
        relay_api: Option<Arc<NodeRelayClient>>,
        eph_tasks_tx: mpsc::Sender<LxTask<()>>,
    ) -> anyhow::Result<Self> {
        let db_clients = persister.read_db_nwc_clients().await?;

        // Skip clients we can't decrypt, rather than failing to start
        let vfs_master_key = persister.vfs_master_key();
        let mut clients = db_clients
            .into_iter()
            .filter_map(|db_client| {
                let client_nostr_pk = db_client.fields.client_nostr_pk;
                let keys = master_key.derive_keys(client_nostr_pk);
                NwcClient::decrypt(vfs_master_key, keys, db_client)
                    .inspect_err(|e| error!("Skipping NWC client: {e:#}"))
                    .ok()
                    .map(|client| (client_nostr_pk, client))
            })
            .collect::<HashMap<_, _>>();

        // The stored info events may predate a change to their format, so
        // re-sign any stale ones.
        let mut rng = SysRng::new();
        let now = TimestampMs::now();
        let mut refreshed = Vec::new();
        for client in clients.values_mut() {
            if client.refresh_info_event(&mut rng, deploy_env, now) {
                refreshed.push(client.encrypt(&mut rng, vfs_master_key));
            }
        }
        let persists = refreshed
            .into_iter()
            .map(|fields| persister.persist_nwc_client(fields));
        for result in future::join_all(persists).await {
            match result {
                Ok(db_client) => {
                    let client_nostr_pk = &db_client.fields.client_nostr_pk;
                    if let Some(client) = clients.get_mut(client_nostr_pk) {
                        client.set_db_timestamps(&db_client);
                    }
                }
                Err(e) =>
                    warn!("Failed to persist refreshed info event: {e:#}"),
            }
        }

        Ok(Self {
            persister,
            master_key,
            relay_api,
            eph_tasks_tx,
            clients: tokio::sync::Mutex::new(clients),
        })
    }

    /// Derives each client's keys from its pk.
    pub(crate) fn master_key(&self) -> &NwcMasterKey {
        &self.master_key
    }

    /// A copy of a client, e.g. to serve its request.
    pub(crate) async fn get(
        &self,
        client_nostr_pk: &NostrPk,
    ) -> Option<NwcClient> {
        self.clients.lock().await.get(client_nostr_pk).cloned()
    }

    /// Lock the clients to read, then write through to the backend.
    pub(crate) async fn lock(&self) -> LockedNwcClients<'_> {
        LockedNwcClients {
            nwc_clients: self,
            clients: self.clients.lock().await,
        }
    }

    /// Push `client`'s info event to the relay in the background, so that
    /// writes aren't delayed by it.
    fn push_info_event(&self, client: &NwcClient) {
        let Some(relay_api) = self.relay_api.clone() else {
            return;
        };
        let client_nostr_pk = *client.client_nostr_pk();
        let event = Bytes::copy_from_slice(client.info_event());
        let task = LxTask::spawn("nwc info event push", async move {
            notifier::push(&relay_api, &client_nostr_pk, event).await
        });
        if self.eph_tasks_tx.try_send(task).is_err() {
            warn!("Couldn't send NWC info event push task");
        }
    }
}

/// Locked [`NwcClients`]. Hold it from the reads a write depends on through
/// the write, so that concurrent writes can't clobber each other.
pub(crate) struct LockedNwcClients<'a> {
    nwc_clients: &'a NwcClients,
    clients: tokio::sync::MutexGuard<'a, HashMap<NostrPk, NwcClient>>,
}

impl LockedNwcClients<'_> {
    pub(crate) fn get(&self, client_nostr_pk: &NostrPk) -> Option<&NwcClient> {
        self.clients.get(client_nostr_pk)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &NwcClient> {
        self.clients.values()
    }

    /// Persist a new `client`, or one replacing the client with its pk, to
    /// the backend, then cache it.
    pub(crate) async fn insert(
        &mut self,
        rng: &mut impl Crng,
        mut client: NwcClient,
    ) -> anyhow::Result<&NwcClient> {
        let persister = &self.nwc_clients.persister;
        let fields = client.encrypt(rng, persister.vfs_master_key());
        let db_client = persister.persist_nwc_client(fields).await?;
        client.set_db_timestamps(&db_client);
        self.nwc_clients.push_info_event(&client);
        let client_nostr_pk = *client.keys.client_nostr_pk();
        let entry = self.clients.entry(client_nostr_pk).insert_entry(client);
        Ok(entry.into_mut())
    }

    /// Cache an updated `client`, then persist it to the backend.
    ///
    /// Like revocable clients, the cache holds the user's intent even if the
    /// persist fails or is cancelled, e.g. after the backend commits but its
    /// response is lost, so restrictions always take effect. The backend
    /// catches up on the next successful persist; until then, a restart
    /// reverts to its state.
    pub(crate) async fn update(
        &mut self,
        rng: &mut impl Crng,
        client: NwcClient,
    ) -> anyhow::Result<&NwcClient> {
        let persister = &self.nwc_clients.persister;
        let fields = client.encrypt(rng, persister.vfs_master_key());
        let client_nostr_pk = *client.keys.client_nostr_pk();
        let info_event_changed = self
            .clients
            .get(&client_nostr_pk)
            .is_none_or(|old| old.info_event != client.info_event);
        let entry = self.clients.entry(client_nostr_pk).insert_entry(client);
        let client = entry.into_mut();
        let db_client = persister.persist_nwc_client(fields).await?;
        client.set_db_timestamps(&db_client);
        if info_event_changed {
            self.nwc_clients.push_info_event(client);
        }
        Ok(client)
    }

    /// Remove a client from the cache, then delete it from the backend. Like
    /// [`Self::update`], the removal takes effect even if the delete fails.
    pub(crate) async fn remove(
        &mut self,
        client_nostr_pk: &NostrPk,
    ) -> anyhow::Result<()> {
        self.clients.remove(client_nostr_pk);
        self.nwc_clients
            .persister
            .delete_nwc_client(*client_nostr_pk)
            .await
    }

    /// Make room for a client with `client_nostr_pk` within `limit` by
    /// removing the oldest invalid clients, if it's new and needs room.
    /// Returns the removed clients' pks.
    pub(crate) async fn evict_invalid(
        &mut self,
        client_nostr_pk: &NostrPk,
        now: TimestampMs,
        limit: usize,
    ) -> anyhow::Result<Vec<NostrPk>> {
        if self.clients.contains_key(client_nostr_pk) {
            return Ok(Vec::new());
        }
        let evictions = select_evictions(self.clients.values(), now, limit)?;
        for client_nostr_pk in &evictions {
            self.remove(client_nostr_pk).await?;
        }
        Ok(evictions)
    }
}

/// The oldest invalid `clients` to evict to make room for another within
/// `limit`. Errors if too few are invalid.
fn select_evictions<'a>(
    clients: impl ExactSizeIterator<Item = &'a NwcClient>,
    now: TimestampMs,
    limit: usize,
) -> anyhow::Result<Vec<NostrPk>> {
    let num_evictions = (clients.len() + 1).saturating_sub(limit);
    if num_evictions == 0 {
        return Ok(Vec::new());
    }

    let mut invalid = clients
        .filter(|client| !client.is_valid_at(now))
        .collect::<Vec<_>>();
    ensure!(
        invalid.len() >= num_evictions,
        "Reached the max of {limit} NWC clients; revoke one to add another"
    );
    invalid.sort_by_key(|client| client.created_at);
    let evictions = invalid
        .into_iter()
        .take(num_evictions)
        .map(|client| *client.keys.client_nostr_pk())
        .collect();
    Ok(evictions)
}

/// NWC (Nostr Wallet Connect) client connection.
///
/// Represents a connection between an external NWC client app and this wallet.
/// The wallet acts as the "wallet service" in NIP-47 terminology.
#[derive(Clone)]
pub(crate) struct NwcClient {
    keys: NwcKeys,
    /// Sensitive data that gets encrypted when stored in the DB.
    data: NwcClientData,
    /// The wallet-signed NIP-47 `13194` info event stored alongside this
    /// client. See [`Self::refresh_info_event`].
    info_event: Vec<u8>,
    /// The time the connection was created.
    created_at: TimestampMs,
    /// The time the connection was last updated.
    updated_at: TimestampMs,
}

/// NWC client data that gets encrypted before storage, so the backend can
/// neither read nor alter it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NwcClientData {
    /// Human-readable label for this connection, set by the user.
    pub label: String,
    /// The NWC methods granted to this connection.
    pub methods: BTreeSet<NwcMethod>,
    /// The NWC notification types granted to this connection.
    pub notification_types: BTreeSet<NwcNotificationType>,
    /// The time after which we reject this connection's requests.
    /// [`None`] means it never expires.
    pub expires_at: Option<TimestampMs>,
    /// Whether this connection has been revoked. Revocation is permanent.
    pub is_revoked: bool,
    /// Optional NWC-08 auth URI `state` token. Set once at creation.
    pub auth_state: Option<NwcAuthState>,
}

impl NwcClientData {
    /// VFS-encrypts this data.
    fn encrypt(
        &self,
        rng: &mut impl Crng,
        vfs_master_key: &AesMasterKey,
        keys: &NwcKeys,
    ) -> Vec<u8> {
        let aad = &Self::aad(keys);
        vfs_master_key.encrypt(rng, aad, None, &|out: &mut Vec<u8>| {
            serde_json::to_writer(out, self)
                .expect("JSON serialization was not implemented correctly");
        })
    }

    /// VFS-decrypts this data.
    fn decrypt(
        vfs_master_key: &AesMasterKey,
        keys: &NwcKeys,
        data: Vec<u8>,
    ) -> anyhow::Result<Self> {
        let aad = &Self::aad(keys);
        let wallet_nostr_pk = keys.wallet_nostr_pk();
        let value = vfs_master_key
            .decrypt(aad, data)
            .context("Failed to decrypt NWC client data")
            .with_context(|| wallet_nostr_pk.to_string())?;
        serde_json::from_slice(&value)
            .context("Failed to deserialize NWC client data")
            .with_context(|| wallet_nostr_pk.to_string())
    }

    /// Binds the ciphertext to both pubkeys, so whoever stores it (the
    /// backend) can't attach it to another client's key, which would let
    /// that client use this connection.
    fn aad(keys: &NwcKeys) -> [&[u8]; 3] {
        [
            NWC_AAD_PREFIX,
            keys.client_nostr_pk().as_slice(),
            keys.wallet_nostr_pk().as_slice(),
        ]
    }
}

impl NwcClient {
    /// The max number of NWC clients per user, like SDK clients.
    pub(crate) const MAX_CLIENTS: usize = RevocableClients::MAX_LEN;
    /// The max label length in bytes, like SDK clients.
    pub(crate) const MAX_LABEL_LEN: usize = RevocableClient::MAX_LABEL_LEN;

    /// Errors if `label` is longer than [`Self::MAX_LABEL_LEN`].
    pub(crate) fn check_label(label: &str) -> anyhow::Result<()> {
        let max = Self::MAX_LABEL_LEN;
        ensure!(
            label.len() <= max,
            "Label must not be longer than {max} bytes",
        );
        Ok(())
    }

    /// Create a client for `client_nostr_pk` and derive its wallet keys.
    /// Rejects invalid x-only public keys up front instead of failing later
    /// during encryption.
    pub(crate) fn new(
        rng: &mut impl Crng,
        nwc_master_key: &NwcMasterKey,
        deploy_env: DeployEnv,
        client_nostr_pk: NostrPk,
        data: NwcClientData,
        now: TimestampMs,
    ) -> anyhow::Result<Self> {
        secp256k1::XOnlyPublicKey::from_slice(client_nostr_pk.as_slice())
            .context("Invalid client Nostr pk")?;
        let keys = nwc_master_key.derive_keys(client_nostr_pk);
        let info_event =
            Self::build_info_event_json(rng, &keys, deploy_env, &data, now);
        Ok(Self {
            keys,
            data,
            info_event,
            created_at: now,
            updated_at: now,
        })
    }

    /// Decrypt an [`NwcClient`] from an encrypted [`DbNwcClient`] record,
    /// rejecting records whose pks don't match `keys`.
    pub(crate) fn decrypt(
        vfs_master_key: &AesMasterKey,
        keys: NwcKeys,
        nwc_client: DbNwcClient,
    ) -> anyhow::Result<Self> {
        let DbNwcClient {
            fields,
            created_at,
            updated_at,
        } = nwc_client;
        ensure!(
            &fields.client_nostr_pk == keys.client_nostr_pk(),
            "NWC client pk mismatch"
        );
        ensure!(
            &fields.wallet_nostr_pk == keys.wallet_nostr_pk(),
            "NWC wallet pk isn't derived from the client pk"
        );

        let data =
            NwcClientData::decrypt(vfs_master_key, &keys, fields.ciphertext)?;
        Ok(Self {
            keys,
            data,
            info_event: fields.info_event,
            created_at,
            updated_at,
        })
    }

    /// Convert to the public client info struct (for API responses).
    pub(crate) fn to_nwc_client_info(
        &self,
        budget: Option<BudgetInfo>,
    ) -> NwcClientInfo {
        NwcClientInfo {
            client_nostr_pk: *self.keys.client_nostr_pk(),
            wallet_nostr_pk: *self.keys.wallet_nostr_pk(),
            label: self.data.label.clone(),
            methods: self.data.methods.clone(),
            notification_types: self.data.notification_types.clone(),
            budget,
            created_at: self.created_at,
            expires_at: self.data.expires_at,
            is_revoked: self.data.is_revoked,
            updated_at: self.updated_at,
        }
    }

    /// This client's signed `13194` info event JSON.
    pub(crate) fn info_event(&self) -> &[u8] {
        &self.info_event
    }

    /// The client public key identifying this client.
    pub(crate) fn client_nostr_pk(&self) -> &NostrPk {
        self.keys.client_nostr_pk()
    }

    /// The key of this client's spending budget.
    pub(crate) fn client_pk(&self) -> ClientPk {
        ClientPk::Nwc(*self.keys.client_nostr_pk())
    }

    /// The NWC methods granted to this client, advertised in its `13194` info
    /// event and in `get_info` responses.
    pub(crate) fn methods(&self) -> &BTreeSet<NwcMethod> {
        &self.data.methods
    }

    /// The NWC notification types granted to this client, advertised in its
    /// `13194` info event and in `get_info` responses.
    pub(crate) fn notification_types(&self) -> &BTreeSet<NwcNotificationType> {
        &self.data.notification_types
    }

    /// When this client expires. [`None`] means it never expires.
    pub(crate) fn expires_at(&self) -> Option<TimestampMs> {
        self.data.expires_at
    }

    /// Whether the client is valid at a given time (not revoked, not expired).
    pub(crate) fn is_valid_at(&self, now: TimestampMs) -> bool {
        !self.is_revoked() && !self.is_expired_at(now)
    }

    /// Whether the client has been revoked. Revocation is permanent.
    pub(crate) fn is_revoked(&self) -> bool {
        self.data.is_revoked
    }

    /// Whether the client is expired at the given time.
    pub(crate) fn is_expired_at(&self, now: TimestampMs) -> bool {
        self.data
            .expires_at
            .is_some_and(|expires_at| now > expires_at)
    }

    /// Encrypt the client data for storage in the DB.
    pub(crate) fn encrypt(
        &self,
        rng: &mut impl Crng,
        vfs_master_key: &AesMasterKey,
    ) -> DbNwcClientFields {
        let ciphertext = self.data.encrypt(rng, vfs_master_key, &self.keys);
        DbNwcClientFields {
            client_nostr_pk: *self.keys.client_nostr_pk(),
            wallet_nostr_pk: *self.keys.wallet_nostr_pk(),
            ciphertext,
            info_event: self.info_event.clone(),
            expires_at: self.data.expires_at,
            is_revoked: self.data.is_revoked,
        }
    }

    /// Adopt the timestamps the backend set when persisting this client.
    fn set_db_timestamps(&mut self, db_client: &DbNwcClient) {
        self.created_at = db_client.created_at;
        self.updated_at = db_client.updated_at;
    }

    /// Re-sign the `13194` info event if it no longer matches what we would
    /// sign today, e.g. because its format changed. Returns whether it changed,
    /// so callers can skip a needless persist.
    pub(crate) fn refresh_info_event(
        &mut self,
        rng: &mut impl Crng,
        deploy_env: DeployEnv,
        now: TimestampMs,
    ) -> bool {
        if !self.info_event_is_stale(deploy_env) {
            return false;
        }

        self.info_event = Self::build_info_event_json(
            rng, &self.keys, deploy_env, &self.data, now,
        );

        true
    }

    /// Whether the stored info event is undecodable, isn't validly signed by
    /// this client's wallet key, or differs in content or tags from what
    /// [`Self::info_event_builder`] produces now.
    fn info_event_is_stale(&self, deploy_env: DeployEnv) -> bool {
        let Ok(stored) =
            serde_json::from_slice::<nostr::Event>(&self.info_event)
        else {
            return true;
        };
        let expected =
            Self::info_event_builder(&self.keys, deploy_env, &self.data)
                .build(self.keys.wallet_keys.public_key);
        stored.pubkey != expected.pubkey
            || stored.content != expected.content
            || stored.tags != expected.tags
            || stored.verify_with_ctx(&SECP256K1).is_err()
    }

    /// Build and sign the `13194` NWC info event.
    fn build_info_event_json(
        rng: &mut impl Crng,
        keys: &NwcKeys,
        deploy_env: DeployEnv,
        data: &NwcClientData,
        now: TimestampMs,
    ) -> Vec<u8> {
        let now = FixedTimestampMsSupplier(now);
        let event = Self::info_event_builder(keys, deploy_env, data)
            .sign_with_ctx(&SECP256K1, rng, &now, &keys.wallet_keys)
            .expect("Signing an info event should never fail");
        serde_json::to_vec(&event).expect("Failed to serialize info event")
    }

    /// Build an unsigned `13194` info event for this client.
    ///
    /// Includes `p`, `relay`, and optional `state` tags for NWC-08 discovery.
    /// Clients assume NIP-04 only when `encryption` is absent, so we always
    /// set it.
    fn info_event_builder(
        keys: &NwcKeys,
        deploy_env: DeployEnv,
        data: &NwcClientData,
    ) -> nostr::EventBuilder {
        let NwcClientData {
            methods,
            notification_types,
            auth_state,
            ..
        } = data;
        let content = methods
            .iter()
            .map(NwcMethod::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        let encryption = nostr::Tag::custom(
            nostr::TagKind::custom("encryption"),
            ["nip44_v2 nip04"],
        );
        let extensions = extensions(methods, notification_types)
            .iter()
            .map(NwcExtension::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        let extensions = nostr::Tag::custom(
            nostr::TagKind::custom("extensions"),
            [extensions],
        );
        let client = convert::to_nostr_pk(keys.client_nostr_pk());
        let relay =
            nostr::Tag::custom(nostr::TagKind::Relay, [relay_url(deploy_env)]);
        let state = auth_state.as_ref().map(|state| {
            nostr::Tag::custom(
                nostr::TagKind::custom("state"),
                [state.as_str()],
            )
        });
        let notifications = (!notification_types.is_empty()).then(|| {
            let notifications = notification_types
                .iter()
                .map(NwcNotificationType::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            nostr::Tag::custom(
                nostr::TagKind::custom("notifications"),
                [notifications],
            )
        });
        nostr::EventBuilder::new(nostr::Kind::WalletConnectInfo, content)
            .tag(nostr::Tag::public_key(client))
            .tag(relay)
            .tags(state)
            .tag(encryption)
            .tag(extensions)
            .tags(notifications)
    }

    /// Apply an update to this client's label, methods, notification types,
    /// expiration, and revocation, re-signing its info event to advertise any
    /// new methods or notification types.
    pub(crate) fn update(
        &mut self,
        rng: &mut impl Crng,
        deploy_env: DeployEnv,
        req: &UpdateNwcClientRequest,
        now: TimestampMs,
    ) -> anyhow::Result<()> {
        if let Some(label) = &req.label {
            Self::check_label(label)?;
        }
        let methods = req
            .methods
            .clone()
            .map(validate_grant_methods)
            .transpose()?;
        // Check the resulting grant, since either may change
        let notification_types = validate_grant_notification_types(
            req.notification_types
                .clone()
                .unwrap_or_else(|| self.data.notification_types.clone()),
            methods.as_ref().unwrap_or(&self.data.methods),
        )?;
        ensure!(
            !(self.data.is_revoked && req.is_revoked == Some(false)),
            "Cannot unrevoke a client"
        );

        if let Some(label) = &req.label {
            self.data.label = label.clone();
        }
        if let Some(methods) = methods {
            self.data.methods = methods;
        }
        self.data.notification_types = notification_types;
        self.refresh_info_event(rng, deploy_env, now);
        if let Some(expires_at) = req.expires_at {
            self.data.expires_at = expires_at;
        }
        if let Some(is_revoked) = req.is_revoked {
            self.data.is_revoked = is_revoked;
        }
        Ok(())
    }

    /// Verify a signed NWC request from this client, then decrypt it.
    ///
    /// Verifying first matters: NIP-04 ciphertexts are unauthenticated, so the
    /// client's signature is all that keeps us from decrypting forgeries, e.g.
    /// as a padding oracle.
    pub(crate) fn open_request(
        &self,
        event: nostr::Event,
        now: TimestampMs,
    ) -> anyhow::Result<NwcRequest> {
        self.verify_request_event(&event, now)
            .context("Invalid NWC request event")?;
        let encryption = NwcEncryption::of_request(&event)?;
        let json = self.decrypt_request(encryption, event.content)?;
        Ok(NwcRequest {
            event_id: event.id,
            encryption,
            json,
        })
    }

    /// Verify a signed NWC request from this client, rejecting requests not
    /// addressed to its wallet service key.
    ///
    /// Doesn't deduplicate requests for idempotency; the `server::nwc` module
    /// docs explain why that's safe.
    fn verify_request_event(
        &self,
        event: &nostr::Event,
        now: TimestampMs,
    ) -> anyhow::Result<()> {
        // Only accept NWC requests
        ensure!(
            event.kind == nostr::Kind::WalletConnectRequest,
            "Expected NWC request (kind 23194)"
        );

        // Prevent replays of old requests
        let created_at = convert::try_from_nostr_ts(event.created_at)?;
        ensure!(
            now.has_within(created_at, constants::NWC_REQUEST_MAX_CLOCK_SKEW),
            "NWC request is too old or too far in the future",
        );

        // Reject expired requests
        if let Some(expiration) = event.tags.expiration() {
            let expiration = convert::try_from_nostr_ts(*expiration)?;
            ensure!(expiration >= now, "NWC request has expired");
        }

        // NWC requests must have a target wallet pk
        let wallet_nostr_pk = event
            .tags
            .public_keys()
            .next()
            .context("Missing wallet pk")?;

        // Check the request is addressed to the client's wallet key
        ensure!(
            &self.keys.wallet_keys.public_key == wallet_nostr_pk,
            "NWC request isn't addressed to the client's wallet pk"
        );

        // Verify event integrity (id + client signature) last, since it's the
        // most expensive check
        ensure!(
            event.pubkey.as_bytes() == self.keys.client_nostr_pk().as_array(),
            "NWC request isn't from this client"
        );
        event
            .verify_with_ctx(&SECP256K1)
            .context("Invalid NWC event id or signature")?;

        Ok(())
    }

    /// Decrypt an NWC request's content.
    ///
    /// Both schemes use ECDH to derive a shared secret from both parties'
    /// keypairs. [NIP-44] then uses authenticated encryption (ChaCha20 +
    /// HMAC-SHA256), so decryption fails if the payload was encrypted with
    /// different keys, protecting against spoofed client pks. [NIP-04] uses
    /// unauthenticated AES-256-CBC; see [`Self::open_request`].
    ///
    /// [NIP-04]: https://github.com/nostr-protocol/nips/blob/master/04.md
    /// [NIP-44]: https://github.com/nostr-protocol/nips/blob/master/44.md
    fn decrypt_request(
        &self,
        encryption: NwcEncryption,
        content: String,
    ) -> anyhow::Result<String> {
        let wallet_nostr_sk = self.keys.wallet_keys.secret_key();
        let client_nostr_pk = convert::to_nostr_pk(self.keys.client_nostr_pk());

        match encryption {
            NwcEncryption::Nip04 =>
                nip04::decrypt(wallet_nostr_sk, &client_nostr_pk, content)
                    .context("Failed to decrypt NIP-04 payload"),
            NwcEncryption::Nip44 =>
                nip44::decrypt(wallet_nostr_sk, &client_nostr_pk, &content)
                    .context("Failed to decrypt NIP-44 payload"),
        }
    }

    /// The longest response JSON [`Self::encrypt_response`] can encrypt:
    /// `nostr`'s NIP-44 v2 plaintext limit.
    pub(crate) const MAX_RESPONSE_LEN: usize = 65_536 - 128;

    /// Encrypt an NWC response's content.
    /// See [`decrypt_request`](Self::decrypt_request) for details.
    pub(crate) fn encrypt_response(
        &self,
        rng: &mut impl Crng,
        encryption: NwcEncryption,
        response_json: &str,
    ) -> anyhow::Result<String> {
        let wallet_nostr_sk = self.keys.wallet_keys.secret_key();
        let client_nostr_pk = convert::to_nostr_pk(self.keys.client_nostr_pk());

        match encryption {
            NwcEncryption::Nip04 => nip04::encrypt_with_rng(
                rng,
                wallet_nostr_sk,
                &client_nostr_pk,
                response_json,
            )
            .context("Failed to encrypt NIP-04 payload"),
            NwcEncryption::Nip44 => nip44::encrypt_with_rng(
                rng,
                wallet_nostr_sk,
                &client_nostr_pk,
                response_json,
                nip44::Version::default(),
            )
            .context("Failed to encrypt NIP-44 payload"),
        }
    }

    /// Build a signed Nostr event for an NWC response.
    ///
    /// The response is tagged with the client's public key and the original
    /// request's event ID, then signed with the wallet service's secret key.
    pub(crate) fn build_response(
        &self,
        rng: &mut impl Crng,
        event_id: nostr::EventId,
        content: String,
    ) -> anyhow::Result<nostr::Event> {
        let kind = nostr::Kind::WalletConnectResponse;
        let client_nostr_pk = convert::to_nostr_pk(self.keys.client_nostr_pk());
        let now = Instant::now();

        let event = nostr::EventBuilder::new(kind, content)
            .tag(nostr::Tag::public_key(client_nostr_pk))
            .tag(nostr::Tag::event(event_id))
            .sign_with_ctx(&SECP256K1, rng, &now, &self.keys.wallet_keys)?;
        Ok(event)
    }

    /// Build this client's signed NWC-02 notification events: the
    /// notification encrypted with each scheme, since NWC-02 asks wallets that
    /// support both to publish both, each tagged with the client's public key
    /// and signed with the wallet service's secret key.
    pub(crate) fn build_notifications(
        &self,
        rng: &mut impl Crng,
        notification_json: &str,
    ) -> anyhow::Result<[nostr::Event; 2]> {
        let client_nostr_pk = convert::to_nostr_pk(self.keys.client_nostr_pk());
        let now = Instant::now();

        let mut build = |encryption: NwcEncryption| {
            let content =
                self.encrypt_response(rng, encryption, notification_json)?;
            let kind = encryption.notification_kind();
            let event = nostr::EventBuilder::new(kind, content)
                .tag(nostr::Tag::public_key(client_nostr_pk))
                .sign_with_ctx(&SECP256K1, rng, &now, &self.keys.wallet_keys)?;
            anyhow::Ok(event)
        };
        Ok([build(NwcEncryption::Nip44)?, build(NwcEncryption::Nip04)?])
    }

    /// Whether to notify this client of a completed payment: it must be valid,
    /// granted `notification_type`, and able to read the payment, which the
    /// client `payer` made.
    pub(crate) fn is_notified_of(
        &self,
        notification_type: &NwcNotificationType,
        payer: Option<&NostrPk>,
        now: TimestampMs,
    ) -> bool {
        let sees_payment = match PaymentVisibility::of(&self.data.methods) {
            PaymentVisibility::All => true,
            PaymentVisibility::Own =>
                payer == Some(self.keys.client_nostr_pk()),
            PaymentVisibility::None => false,
        };
        self.is_valid_at(now)
            && self.data.notification_types.contains(notification_type)
            && sees_payment
    }
}

/// Return the NWC extensions available to a client with these `methods` and
/// `notification_types`.
pub(crate) fn extensions(
    methods: &BTreeSet<NwcMethod>,
    notification_types: &BTreeSet<NwcNotificationType>,
) -> BTreeSet<NwcExtension> {
    let method_extensions = methods.iter().filter_map(NwcMethod::extension);
    let notification_extensions = notification_types
        .iter()
        .filter_map(NwcNotificationType::extension);
    let mut extensions = method_extensions
        .chain(notification_extensions)
        .collect::<BTreeSet<_>>();
    extensions.insert(NwcExtension::Metadata);
    extensions.insert(NwcExtension::ClientInitiatedConnections);
    extensions
}

/// The NIP-47 transaction for a payment, or `None` if NWC can't represent it,
/// e.g. on-chain payments.
pub(crate) fn into_nwc_transaction(
    pwm: PaymentWithMetadata,
) -> Option<NwcTransaction> {
    let payment = &pwm.payment;
    let payment_hash = payment.payment_hash()?;

    let transaction_type = match payment.direction() {
        PaymentDirection::Inbound => NwcTransactionType::Incoming,
        PaymentDirection::Outbound => NwcTransactionType::Outgoing,
        PaymentDirection::Info => return None,
    };
    let (tx_state, settled_at) = match (payment.status(), transaction_type) {
        (PaymentStatus::Pending, _) => (NwcTransactionState::Pending, None),
        (PaymentStatus::Completed, _) =>
            (NwcTransactionState::Settled, payment.finalized_at()),
        // Incoming payments only fail if their invoice expired or was
        // canceled. Either way, it can't be paid.
        (PaymentStatus::Failed, NwcTransactionType::Incoming) =>
            (NwcTransactionState::Expired, None),
        (PaymentStatus::Failed, NwcTransactionType::Outgoing) =>
            (NwcTransactionState::Failed, None),
    };
    let created_at = payment.created_at().unwrap_or_else(TimestampMs::now);

    let invoice = pwm.metadata.invoice.as_deref().cloned();
    Some(NwcTransaction {
        transaction_type,
        state: tx_state,
        description: invoice
            .as_ref()
            .and_then(Invoice::description_str)
            .map(str::to_owned),
        description_hash: invoice.as_ref().and_then(Invoice::description_hash),
        preimage: payment.preimage(),
        payment_hash,
        // Unpaid amountless invoices have no amount
        amount_msat: payment.amount().map_or(0, |amount| amount.msat()),
        fees_paid_msat: payment.fee().msat(),
        created_at_secs: created_at.to_secs(),
        expires_at_secs: payment.expires_at().map(TimestampMs::to_secs),
        settled_at_secs: settled_at.map(TimestampMs::to_secs),
        invoice,
        metadata: pwm.metadata.opaque_metadata,
    })
}

/// A client's budget as an NWC-13 budget.
pub(crate) fn into_nwc_budget(info: BitcoinBudgetInfo) -> NwcBudget {
    let (renews_at_secs, renewal_period) = match info.next_reset {
        Some(reset) => {
            let period = nearest_renewal_period(reset.unit, reset.n);
            (Some(reset.at.to_secs()), period)
        }
        None => (None, NwcBudgetRenewalPeriod::Never),
    };
    NwcBudget {
        used_budget_msat: info.limit.saturating_sub(info.spendable).msat(),
        total_budget_msat: info.limit.msat(),
        renews_at_secs,
        renewal_period,
    }
}

/// The NWC renewal period nearest by ratio to `n` `unit`s, e.g. every 2 weeks
/// is `weekly`, and every 4 months is `yearly`. NWC only has these coarse
/// periods, so we map our finer-grained resets onto the nearest one.
fn nearest_renewal_period(
    unit: CalendarUnit,
    n: NonZeroU8,
) -> NwcBudgetRenewalPeriod {
    let unit_days = match unit {
        CalendarUnit::Day => 1,
        CalendarUnit::Week => 7,
        CalendarUnit::Month => 30,
        CalendarUnit::Year => 365,
    };
    let days = unit_days * u64::from(n.get());

    // Nearest by ratio is nearest on a log scale, so each boundary is the
    // geometric mean of the adjacent periods' lengths, e.g. √(1 × 7) days.
    match days * days {
        0..=7 => NwcBudgetRenewalPeriod::Daily,
        8..=210 => NwcBudgetRenewalPeriod::Weekly,
        211..=10_950 => NwcBudgetRenewalPeriod::Monthly,
        _ => NwcBudgetRenewalPeriod::Yearly,
    }
}

/// How a Lexe client can grant an NWC method to an NWC client.
pub(crate) enum MethodGrant {
    /// Every NWC client is granted the method.
    Always,
    /// The Lexe client must hold this permission.
    Requires(Permission),
    /// This wallet doesn't support the method.
    Unsupported,
}

/// How a Lexe client can grant `method` to an NWC client.
pub(crate) fn method_grant(method: &NwcMethod) -> MethodGrant {
    match method {
        // Clients may call it to check their connection
        NwcMethod::GetInfo => MethodGrant::Always,
        // It reveals only the client's own budget
        NwcMethod::GetBudget => MethodGrant::Always,
        NwcMethod::MakeInvoice =>
            MethodGrant::Requires(Permission::CreateInvoice),
        NwcMethod::LookupInvoice =>
            MethodGrant::Requires(Permission::GetPaymentById),
        NwcMethod::ListTransactions =>
            MethodGrant::Requires(Permission::GetUpdatedPayments),
        NwcMethod::GetBalance => MethodGrant::Requires(Permission::NodeInfo),
        NwcMethod::PayInvoice => MethodGrant::Requires(Permission::PayInvoice),
        NwcMethod::MakeHoldInvoice
        | NwcMethod::CancelHoldInvoice
        | NwcMethod::SettleHoldInvoice
        | NwcMethod::PayKeysend
        | NwcMethod::LookupPayment
        | NwcMethod::MakeOffer
        | NwcMethod::Pay
        | NwcMethod::Receive
        | NwcMethod::Unknown(_) => MethodGrant::Unsupported,
    }
}

/// Validate the NWC methods a Lexe client requests to grant an NWC client.
/// Returns them plus those every client is granted.
pub(crate) fn validate_grant_methods(
    mut methods: BTreeSet<NwcMethod>,
) -> anyhow::Result<BTreeSet<NwcMethod>> {
    let mut grants_any = false;
    for method in &methods {
        match method_grant(method) {
            MethodGrant::Always => (),
            MethodGrant::Requires(_) => grants_any = true,
            MethodGrant::Unsupported =>
                bail!("Unsupported NWC method: {method}"),
        }
    }
    // A client granted only what every client is granted is useless
    ensure!(
        grants_any,
        "Must grant at least one NWC method besides `get_info` and \
         `get_budget`"
    );
    let always = NwcMethod::KNOWN_VARIANTS.iter().filter(|method| {
        match method_grant(method) {
            MethodGrant::Always => true,
            MethodGrant::Requires(_) | MethodGrant::Unsupported => false,
        }
    });
    methods.extend(always.cloned());
    Ok(methods)
}

/// Validate the NWC notification types a Lexe client requests to grant an NWC
/// client granted `methods`. A client is only notified of payments it could
/// already read, so it must be granted a method that reads payments, which in
/// turn requires the Lexe client to hold a permission to read them.
pub(crate) fn validate_grant_notification_types(
    notification_types: BTreeSet<NwcNotificationType>,
    methods: &BTreeSet<NwcMethod>,
) -> anyhow::Result<BTreeSet<NwcNotificationType>> {
    for notification_type in &notification_types {
        match notification_type {
            NwcNotificationType::PaymentReceived
            | NwcNotificationType::PaymentSent => (),
            NwcNotificationType::HoldInvoiceAccepted
            | NwcNotificationType::Unknown(_) =>
                bail!("Unsupported NWC notification type: {notification_type}"),
        }
    }
    let reads_payments =
        PaymentVisibility::of(methods) != PaymentVisibility::None;
    ensure!(
        notification_types.is_empty() || reads_payments,
        "NWC notifications require `lookup_invoice` or `list_transactions`"
    );
    Ok(notification_types)
}

/// Which of the user's payments an NWC client can read.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum PaymentVisibility {
    None,
    /// Only those it made, since it can only look payments up by hash.
    Own,
    All,
}

impl PaymentVisibility {
    /// The payments an NWC client granted `methods` can read.
    fn of(methods: &BTreeSet<NwcMethod>) -> Self {
        methods
            .iter()
            .map(Self::of_method)
            .max()
            .unwrap_or(Self::None)
    }

    fn of_method(method: &NwcMethod) -> Self {
        match method {
            NwcMethod::ListTransactions => Self::All,
            NwcMethod::LookupInvoice => Self::Own,
            // `make_invoice` and `pay_invoice` only return the payment they
            // create, as they create it
            NwcMethod::GetInfo
            | NwcMethod::GetBalance
            | NwcMethod::GetBudget
            | NwcMethod::MakeInvoice
            | NwcMethod::PayInvoice => Self::None,
            // Unsupported, so never granted
            NwcMethod::MakeHoldInvoice
            | NwcMethod::CancelHoldInvoice
            | NwcMethod::SettleHoldInvoice
            | NwcMethod::PayKeysend
            | NwcMethod::LookupPayment
            | NwcMethod::MakeOffer
            | NwcMethod::Pay
            | NwcMethod::Receive
            | NwcMethod::Unknown(_) => Self::None,
        }
    }
}

/// The permissions a Lexe client must hold to grant an NWC client `methods`.
pub(crate) fn required_permissions(
    methods: &BTreeSet<NwcMethod>,
) -> ClientPermissions {
    let permissions = methods
        .iter()
        .filter_map(|method| match method_grant(method) {
            MethodGrant::Requires(permission) => Some(permission),
            MethodGrant::Always | MethodGrant::Unsupported => None,
        })
        .collect();
    ClientPermissions {
        scopes: BTreeSet::new(),
        permissions,
    }
}

#[derive(Copy, Clone)]
struct FixedTimestampMsSupplier(pub TimestampMs);

impl nostr::types::time::TimeSupplier for FixedTimestampMsSupplier {
    type Now = Self;
    type StartingPoint = SystemTime;

    fn now(&self) -> Self::StartingPoint {
        self.0.to_system_time()
    }

    fn instant_now(&self) -> Self::Now {
        *self
    }

    fn starting_point(&self) -> Self::StartingPoint {
        SystemTime::UNIX_EPOCH
    }

    fn duration_since_starting_point(
        &self,
        now: Self::StartingPoint,
    ) -> Duration {
        now.duration_since(self.starting_point())
            .unwrap_or_default()
    }

    fn elapsed_instant_since(
        &self,
        now: Self::Now,
        since: Self::Now,
    ) -> Duration {
        now.0.saturating_duration_since(since.0)
    }

    fn elapsed_since(
        &self,
        now: Self::StartingPoint,
        since: Self::StartingPoint,
    ) -> Duration {
        now.duration_since(since).unwrap_or_default()
    }
}

impl std::ops::Sub for FixedTimestampMsSupplier {
    type Output = Duration;

    fn sub(self, rhs: Self) -> Self::Output {
        self.0.saturating_duration_since(rhs.0)
    }
}

#[cfg(test)]
mod test {
    use lexe_api::budget::NextBudgetReset;
    use lexe_common::{sat, time::TimestampMs};
    use lexe_crypto::{aes::AesMasterKey, rng::FastRng};

    use super::*;

    fn test_vfs_master_key() -> AesMasterKey {
        let key_bytes = [42u8; 32];
        AesMasterKey::new(&key_bytes)
    }

    fn test_nwc_master_key() -> NwcMasterKey {
        NwcMasterKey::from_root_seed(&RootSeed::from_u64(20261014))
    }

    fn test_data(label: &str) -> NwcClientData {
        NwcClientData {
            label: label.to_owned(),
            methods: BTreeSet::from([
                NwcMethod::GetInfo,
                NwcMethod::MakeInvoice,
            ]),
            expires_at: None,
            is_revoked: false,
            auth_state: None,
            notification_types: BTreeSet::new(),
        }
    }

    fn new_test_client(
        rng: &mut impl Crng,
        nwc_master_key: &NwcMasterKey,
        data: NwcClientData,
        now: TimestampMs,
    ) -> (NwcClient, nostr::Keys) {
        let client_keys = nostr::Keys::generate_with_rng(rng);
        let client_nostr_pk =
            NostrPk::from_array(client_keys.public_key().to_bytes());
        let client = NwcClient::new(
            rng,
            nwc_master_key,
            DeployEnv::Dev,
            client_nostr_pk,
            data,
            now,
        )
        .unwrap();
        (client, client_keys)
    }

    #[test]
    fn test_verify_request_event() {
        let nwc_master_key = test_nwc_master_key();
        let mut rng = FastRng::from_u64(2026100801);
        let now = TimestampMs::from_secs_u32(2026100801);
        let supplier = FixedTimestampMsSupplier(now);
        let (client, keys) =
            new_test_client(&mut rng, &nwc_master_key, test_data("test"), now);

        let stranger = nostr::Keys::generate_with_rng(&mut rng);
        let wallet_pk = convert::to_nostr_pk(client.keys.wallet_nostr_pk());
        let now = TimestampMs::from_secs_u32(1_000_000);
        let now_nostr = convert::to_nostr_ts(now);

        let builder = nostr::EventBuilder::new(
            nostr::Kind::WalletConnectRequest,
            "ciphertext",
        )
        .custom_created_at(now_nostr);
        let mut sign = |builder: nostr::EventBuilder| {
            builder
                .sign_with_ctx(&SECP256K1, &mut rng, &supplier, &keys)
                .unwrap()
        };
        let request =
            sign(builder.clone().tag(nostr::Tag::public_key(wallet_pk)));

        let do_verify = |event, now| client.verify_request_event(event, now);
        do_verify(&request, now).unwrap();

        // Each field is bound to the signature, including the timestamp.
        let mut tampered = request.clone();
        tampered.content.push('x');
        do_verify(&tampered, now).unwrap_err();

        let mut tampered = request.clone();
        tampered.created_at = nostr::Timestamp::from_secs(1_000_001);
        do_verify(&tampered, now).unwrap_err();

        let mut tampered = request.clone();
        tampered.id = nostr::EventId::all_zeros();
        do_verify(&tampered, now).unwrap_err();

        let mut tampered = request.clone();
        tampered.sig = sign(builder.clone()).sig;
        do_verify(&tampered, now).unwrap_err();

        let wrong_kind = sign(
            nostr::EventBuilder::text_note("ciphertext")
                .custom_created_at(now_nostr)
                .tag(nostr::Tag::public_key(wallet_pk)),
        );
        do_verify(&wrong_kind, now).unwrap_err();

        let missing_wallet = sign(builder.clone());
        do_verify(&missing_wallet, now).unwrap_err();

        let wrong_wallet = sign(
            builder
                .clone()
                .tag(nostr::Tag::public_key(stranger.public_key())),
        );
        do_verify(&wrong_wallet, now).unwrap_err();

        let expired =
            sign(builder.clone().tag(nostr::Tag::public_key(wallet_pk)).tag(
                nostr::Tag::expiration(nostr::Timestamp::from_secs(999_999)),
            ));
        do_verify(&expired, now).unwrap_err();

        let unexpired =
            sign(builder.clone().tag(nostr::Tag::public_key(wallet_pk)).tag(
                nostr::Tag::expiration(nostr::Timestamp::from_secs(1_000_001)),
            ));
        do_verify(&unexpired, now).unwrap();

        let wrong_client = builder
            .tag(nostr::Tag::public_key(wallet_pk))
            .sign_with_ctx(&SECP256K1, &mut rng, &supplier, &stranger)
            .unwrap();
        do_verify(&wrong_client, now).unwrap_err();
    }

    #[test]
    fn test_verify_request_timestamp() {
        let nwc_master_key = test_nwc_master_key();
        let mut rng = FastRng::from_u64(2026100802);
        let now = TimestampMs::from_secs_u32(2026100802);
        let (client, keys) =
            new_test_client(&mut rng, &nwc_master_key, test_data("test"), now);
        let wallet_pk = convert::to_nostr_pk(client.keys.wallet_nostr_pk());
        let now = 1_000_000;
        let skew = constants::NWC_REQUEST_MAX_CLOCK_SKEW.as_secs();

        let do_verify =
            |event: &nostr::Event, now| client.verify_request_event(event, now);

        for (created_at, accepted) in [
            (0, false),
            (now - skew - 1, false),
            (now - skew, true),
            (now, true),
            (now + skew, true),
            (now + skew + 1, false),
            (u64::MAX, false),
        ] {
            let now = TimestampMs::from_secs(now).unwrap();
            let created_at = nostr::Timestamp::from_secs(created_at);
            let expiration = nostr::Timestamp::from_secs(now.to_u64() + 3600);

            // An explicit future expiration must not extend the clock window.
            let event = nostr::EventBuilder::new(
                nostr::Kind::WalletConnectRequest,
                "ciphertext",
            )
            .custom_created_at(created_at)
            .tag(nostr::Tag::public_key(wallet_pk))
            .tag(nostr::Tag::expiration(expiration))
            .sign_with_ctx(
                &SECP256K1,
                &mut rng,
                &Instant::now(), /* unused b/c we pass in custom_created_at */
                &keys,
            )
            .unwrap();

            let result = do_verify(&event, now).is_ok();
            assert_eq!(result, accepted);
        }
    }

    /// [`NwcClient::open_request`] verifies a request before decrypting it,
    /// since NIP-04 ciphertexts are unauthenticated.
    #[test]
    fn test_open_request_verifies_first() {
        let mut rng = FastRng::from_u64(2026111903);
        let now = TimestampMs::from_secs_u32(2026111903);
        let (client, keys) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("test"),
            now,
        );
        let wallet_pk = convert::to_nostr_pk(client.keys.wallet_nostr_pk());

        // Undecryptable NIP-04 content
        let content = "garbage?iv=AAAAAAAAAAAAAAAAAAAAAA==";
        let request = nostr::EventBuilder::new(
            nostr::Kind::WalletConnectRequest,
            content,
        )
        .custom_created_at(convert::to_nostr_ts(now))
        .tag(nostr::Tag::public_key(wallet_pk))
        .sign_with_ctx(&SECP256K1, &mut rng, &Instant::now(), &keys)
        .unwrap();

        let mut forged = request.clone();
        forged.content.push('x');
        let Err(err) = client.open_request(forged, now) else {
            panic!("Opened a forged request");
        };
        assert!(format!("{err:#}").contains("signature"), "{err:#}");

        let Err(err) = client.open_request(request, now) else {
            panic!("Opened an undecryptable request");
        };
        assert!(format!("{err:#}").contains("Failed to decrypt"), "{err:#}");
    }

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let mut rng = FastRng::from_u64(2025121301);
        let master_key = test_vfs_master_key();

        let data = NwcClientData {
            expires_at: Some(TimestampMs::from_secs_u32(2025121301)),
            ..test_data("Test Connection")
        };
        let keys =
            test_nwc_master_key().derive_keys(NostrPk::from_array([2u8; 32]));

        let encrypted = data.encrypt(&mut rng, &master_key, &keys);
        let decrypted = NwcClientData::decrypt(&master_key, &keys, encrypted)
            .expect("Decryption should succeed");

        assert_eq!(data, decrypted);
    }

    #[test]
    fn test_decrypt_with_wrong_key_or_pks_fails() {
        let mut rng = FastRng::from_u64(2025121302);
        let master_key = test_vfs_master_key();
        let wrong_key = AesMasterKey::new(&[99u8; 32]);

        let data = test_data("Test");
        let nwc_master_key = test_nwc_master_key();
        let client_pk = NostrPk::from_array([2u8; 32]);
        let other_pk = NostrPk::from_array([4u8; 32]);
        let keys = nwc_master_key.derive_keys(client_pk);
        let other = nwc_master_key.derive_keys(other_pk);

        let encrypted = data.encrypt(&mut rng, &master_key, &keys);
        let decrypt =
            |key, keys| NwcClientData::decrypt(key, keys, encrypted.clone());

        decrypt(&master_key, &keys).unwrap();
        decrypt(&wrong_key, &keys).unwrap_err();
        // The ciphertext is bound to its client and wallet pks
        let other_client = NwcKeys {
            client_nostr_pk: other_pk,
            wallet_keys: keys.wallet_keys.clone(),
        };
        let other_wallet = NwcKeys {
            client_nostr_pk: client_pk,
            wallet_keys: other.wallet_keys.clone(),
        };
        decrypt(&master_key, &other_client).unwrap_err();
        decrypt(&master_key, &other_wallet).unwrap_err();
    }

    #[test]
    fn test_nwc_connection_new() {
        let mut rng = FastRng::from_u64(2025121303);
        let now = TimestampMs::from_secs_u32(2025121303);
        let label = "My NWC Connection".to_string();

        let nwc_master_key = test_nwc_master_key();
        let (client, _) =
            new_test_client(&mut rng, &nwc_master_key, test_data(&label), now);
        assert_eq!(client.data.label, label);

        // A client pk must be a valid x-only public key
        let not_a_point = NostrPk::from_array([0xff; 32]);
        let data = test_data(&label);
        let result = NwcClient::new(
            &mut rng,
            &nwc_master_key,
            DeployEnv::Dev,
            not_a_point,
            data,
            now,
        );
        assert!(result.is_err());
    }

    #[test]
    fn test_db_client_roundtrip() {
        let nwc_master_key = test_nwc_master_key();
        let mut rng = FastRng::from_u64(2025121305);
        let now = TimestampMs::from_secs_u32(2025121305);
        let master_key = test_vfs_master_key();
        let label = "Test Label".to_string();

        let (client, _) =
            new_test_client(&mut rng, &nwc_master_key, test_data(&label), now);

        let client_pk = *client.keys.client_nostr_pk();
        let db_client = DbNwcClient {
            fields: client.encrypt(&mut rng, &master_key),
            created_at: client.created_at,
            updated_at: client.updated_at,
        };

        let keys = nwc_master_key.derive_keys(client_pk);
        let restored = NwcClient::decrypt(&master_key, keys, db_client)
            .expect("Should restore connection");

        assert_eq!(
            client.keys.client_nostr_pk(),
            restored.keys.client_nostr_pk()
        );
        assert_eq!(
            client.keys.wallet_nostr_pk(),
            restored.keys.wallet_nostr_pk()
        );
        assert_eq!(client.data.label, restored.data.label);
    }

    /// Wallet service keys must never change, or NWC connections break.
    #[test]
    fn nwc_master_key_snapshot() {
        let seed = RootSeed::from_u64(20240506);
        let nwc_master_key = NwcMasterKey::from_root_seed(&seed);
        let keys = nwc_master_key.derive_keys(NostrPk::from_array([0x42; 32]));
        assert_eq!(
            keys.wallet_keys.secret_key().to_secret_hex(),
            "5e4089593d33c1dbb8ac1627211b24496ba6c85dcfab538ccf2703bc275846f9",
        );
    }

    /// The backend can't attach a stored client's record to another client pk.
    #[test]
    fn test_decrypt_rejects_forged_records() {
        let mut rng = FastRng::from_u64(2026101401);
        let now = TimestampMs::from_secs_u32(2026101401);
        let master_key = test_vfs_master_key();
        let nwc_master_key = test_nwc_master_key();
        let (client, _) =
            new_test_client(&mut rng, &nwc_master_key, test_data("test"), now);
        let fields = client.encrypt(&mut rng, &master_key);
        let attacker_pk = NostrPk::from_array([0x69; 32]);
        let attacker_wallet_pk =
            *nwc_master_key.derive_keys(attacker_pk).wallet_nostr_pk();
        let decrypt = |fields| {
            let keys = nwc_master_key.derive_keys(attacker_pk);
            let db_client = DbNwcClient {
                fields,
                created_at: now,
                updated_at: now,
            };
            NwcClient::decrypt(&master_key, keys, db_client).map(|_| ())
        };

        // Keys for a different client than the record's
        decrypt(fields.clone()).unwrap_err();

        // The victim's record under the attacker's client pk, whose derived
        // wallet pk differs
        let mut forged = fields;
        forged.client_nostr_pk = attacker_pk;
        decrypt(forged.clone()).unwrap_err();

        // Even with the attacker's derived wallet pk, the ciphertext is still
        // bound to the victim's pks
        forged.wallet_nostr_pk = attacker_wallet_pk;
        let err = decrypt(forged).unwrap_err();
        assert!(format!("{err:#}").contains("Failed to decrypt"), "{err:#}");
    }

    #[test]
    fn test_update() {
        let mut rng = FastRng::from_u64(2025121306);
        let now = TimestampMs::from_secs_u32(2025121306);
        let (mut client, _) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("Original Label"),
            now,
        );
        let client_nostr_pk = *client.keys.client_nostr_pk();
        let update = |label, methods, expires_at| UpdateNwcClientRequest {
            client_nostr_pk,
            label,
            methods,
            expires_at,
            budget: Default::default(),
            is_revoked: None,
            notification_types: None,
        };

        // Labels are at most `MAX_LABEL_LEN` bytes
        let max_label = "x".repeat(NwcClient::MAX_LABEL_LEN);
        let req = update(Some(max_label.clone()), None, None);
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        assert_eq!(client.data.label, max_label);
        let long_label = "x".repeat(NwcClient::MAX_LABEL_LEN + 1);
        let req = update(Some(long_label), None, None);
        client
            .update(&mut rng, DeployEnv::Dev, &req, now)
            .unwrap_err();
        assert_eq!(client.data.label, max_label);

        // An invalid update changes nothing
        let unsupported = BTreeSet::from([NwcMethod::PayKeysend]);
        let req = update(Some("Invalid".to_owned()), Some(unsupported), None);
        client
            .update(&mut rng, DeployEnv::Dev, &req, now)
            .unwrap_err();
        assert_eq!(client.data.label, max_label);

        // New methods are granted and advertised
        let methods = BTreeSet::from([NwcMethod::GetBalance]);
        let req = update(None, Some(methods), None);
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        let granted = BTreeSet::from([
            NwcMethod::GetInfo,
            NwcMethod::GetBalance,
            NwcMethod::GetBudget,
        ]);
        assert_eq!(client.data.methods, granted);
        assert!(!client.info_event_is_stale(DeployEnv::Dev));

        // Notification types are granted and advertised, unless unsupported
        // or the client can't read payments
        let set_notifications =
            |notification_types, methods| UpdateNwcClientRequest {
                notification_types: Some(notification_types),
                ..update(None, methods, None)
            };
        let received = BTreeSet::from([NwcNotificationType::PaymentReceived]);
        let req = set_notifications(received.clone(), None);
        client
            .update(&mut rng, DeployEnv::Dev, &req, now)
            .unwrap_err();
        let lookup = BTreeSet::from([NwcMethod::LookupInvoice]);
        let unknown = NwcNotificationType::Unknown(Box::from("hold_invoice"));
        let req =
            set_notifications(BTreeSet::from([unknown]), Some(lookup.clone()));
        client
            .update(&mut rng, DeployEnv::Dev, &req, now)
            .unwrap_err();
        assert!(client.notification_types().is_empty());
        let req = set_notifications(received.clone(), Some(lookup));
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        assert_eq!(client.notification_types(), &received);
        assert!(!client.info_event_is_stale(DeployEnv::Dev));
        // Nor can it later lose its payment reads while keeping notifications
        let methods = BTreeSet::from([NwcMethod::GetBalance]);
        let req = update(None, Some(methods), None);
        client
            .update(&mut rng, DeployEnv::Dev, &req, now)
            .unwrap_err();

        // The expiration can be set and cleared
        let req = update(None, None, Some(Some(now)));
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        assert_eq!(client.expires_at(), Some(now));
        let req = update(None, None, Some(None));
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        assert_eq!(client.expires_at(), None);

        // Revocation is permanent
        let revoke = |is_revoked| UpdateNwcClientRequest {
            is_revoked: Some(is_revoked),
            ..update(None, None, None)
        };
        client
            .update(&mut rng, DeployEnv::Dev, &revoke(true), now)
            .unwrap();
        assert!(client.is_revoked());
        client
            .update(&mut rng, DeployEnv::Dev, &revoke(false), now)
            .unwrap_err();
        client
            .update(&mut rng, DeployEnv::Dev, &revoke(true), now)
            .unwrap();
        assert!(client.is_revoked());
    }

    /// Clients are notified of a payment only if they're valid, granted its
    /// notification type, and can read it.
    #[test]
    fn test_is_notified_of() {
        let mut rng = FastRng::from_u64(20261118);
        let now = TimestampMs::from_secs_u32(20261118);
        let received = NwcNotificationType::PaymentReceived;
        let sent = NwcNotificationType::PaymentSent;
        let mut client = |methods: &[NwcMethod], expires_at| {
            let data = NwcClientData {
                methods: BTreeSet::from_iter(methods.iter().cloned()),
                notification_types: BTreeSet::from([received.clone()]),
                expires_at,
                ..test_data("test")
            };
            new_test_client(&mut rng, &test_nwc_master_key(), data, now).0
        };

        // A client with `lookup_invoice` sees its own payments, but not
        // others'
        let methods = [NwcMethod::MakeInvoice, NwcMethod::LookupInvoice];
        let own = client(&methods, None);
        let payer = *own.client_nostr_pk();
        assert!(own.is_notified_of(&received, Some(&payer), now));
        assert!(!own.is_notified_of(&received, None, now));
        // ... and only those of its granted types
        assert!(!own.is_notified_of(&sent, Some(&payer), now));

        // A client that can't read payments sees none
        let blind = client(&[NwcMethod::MakeInvoice], None);
        let payer = *blind.client_nostr_pk();
        assert!(!blind.is_notified_of(&received, Some(&payer), now));

        // `list_transactions` sees every payment
        let lister = client(&[NwcMethod::ListTransactions], None);
        assert!(lister.is_notified_of(&received, None, now));
        assert!(lister.is_notified_of(&received, Some(&payer), now));

        // Expired clients aren't notified
        let expired = client(&[NwcMethod::ListTransactions], Some(now));
        let later = now.saturating_add(Duration::from_secs(1));
        assert!(!expired.is_notified_of(&received, None, later));
    }

    /// Evict the oldest invalid clients, just enough to fit another.
    #[test]
    fn test_select_evictions() {
        let mut rng = FastRng::from_u64(20261117);
        let now = TimestampMs::from_secs_u32(20261117);
        let mut client = |created_secs, expires_at, is_revoked| {
            let data = NwcClientData {
                expires_at,
                is_revoked,
                ..test_data("test")
            };
            let created_at = TimestampMs::from_secs_u32(created_secs);
            new_test_client(&mut rng, &test_nwc_master_key(), data, created_at)
                .0
        };
        let expired = Some(TimestampMs::from_secs_u32(1));
        let valid = client(1, None, false);
        let old_expired = client(2, expired, false);
        let new_revoked = client(3, None, true);
        let pk = |client: &NwcClient| *client.keys.client_nostr_pk();
        let select = |clients: &[&NwcClient], limit| {
            select_evictions(clients.iter().copied(), now, limit)
        };

        // Room for another
        let clients = [&valid, &new_revoked, &old_expired];
        assert_eq!(select(&clients, 4).unwrap(), []);
        // Full
        assert_eq!(select(&clients, 3).unwrap(), [pk(&old_expired)]);
        // Over the limit, e.g. if it was lowered
        let evictions = select(&clients, 2).unwrap();
        assert_eq!(evictions, [pk(&old_expired), pk(&new_revoked)]);
        // Too few invalid clients
        select(&clients, 1).unwrap_err();
    }

    #[test]
    fn test_refresh_info_event() {
        let mut rng = FastRng::from_u64(2025121310);
        let now = TimestampMs::from_secs_u32(2025121310);
        let (mut client, _) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("test"),
            now,
        );

        // A fresh client has an info event, no refresh required.
        assert!(!client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        let event: nostr::Event =
            serde_json::from_slice(&client.info_event).unwrap();
        event.verify().unwrap();
        assert_eq!(event.pubkey, client.keys.wallet_keys.public_key);
        assert_eq!(event.content, "get_info make_invoice");
        let encryption = event
            .tags
            .find(nostr::TagKind::custom("encryption"))
            .expect("Missing encryption tag");
        assert_eq!(encryption.content(), Some("nip44_v2 nip04"));
        let client_pk = convert::to_nostr_pk(client.client_nostr_pk());
        let p_tags = event.tags.public_keys().collect::<Vec<_>>();
        assert_eq!(p_tags, [&client_pk]);
        let relay = event
            .tags
            .find(nostr::TagKind::Relay)
            .expect("Missing relay tag");
        assert_eq!(relay.content(), Some(DEV_RELAY));

        // Refreshing again is a no-op...
        assert!(!client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        // ...until the stored event advertises something else.
        let keys = client.keys.wallet_keys.clone();
        let stale = nostr::EventBuilder::new(
            nostr::Kind::WalletConnectInfo,
            "get_info",
        )
        .sign_with_ctx(&SECP256K1, &mut rng, &Instant::now(), &keys)
        .unwrap();
        client.info_event = serde_json::to_vec(&stale).unwrap();
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        // Or names another relay.
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Prod, now));
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        // Undecodable stored events are also stale.
        client.info_event = b"garbage".to_vec();
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        // As are current events signed by another key or with a bad signature.
        let fresh =
            serde_json::from_slice::<nostr::Event>(&client.info_event).unwrap();
        let stranger = nostr::Keys::generate_with_rng(&mut rng);
        let foreign = NwcClient::info_event_builder(
            &client.keys,
            DeployEnv::Dev,
            &client.data,
        )
        .sign_with_ctx(&SECP256K1, &mut rng, &Instant::now(), &stranger)
        .unwrap();
        client.info_event = serde_json::to_vec(&foreign).unwrap();
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Dev, now));

        let mut forged = fresh;
        forged.sig = foreign.sig;
        client.info_event = serde_json::to_vec(&forged).unwrap();
        assert!(client.refresh_info_event(&mut rng, DeployEnv::Dev, now));
    }

    /// An NWC-08 client's info event echoes its auth state, including after an
    /// update re-signs it.
    #[test]
    fn test_info_event_auth_state() {
        let mut rng = FastRng::from_u64(20261202);
        let now = TimestampMs::from_secs_u32(20261202);
        let nwc_master_key = test_nwc_master_key();
        let state = |client: &NwcClient| {
            serde_json::from_slice::<nostr::Event>(&client.info_event)
                .unwrap()
                .tags
                .find(nostr::TagKind::custom("state"))
                .and_then(nostr::Tag::content)
                .map(str::to_owned)
        };

        let (classic, _) =
            new_test_client(&mut rng, &nwc_master_key, test_data("a"), now);
        assert_eq!(state(&classic), None);

        let auth_state = "ab".repeat(16).parse::<NwcAuthState>().unwrap();
        let data = NwcClientData {
            auth_state: Some(auth_state.clone()),
            ..test_data("b")
        };
        let (mut client, _) =
            new_test_client(&mut rng, &nwc_master_key, data, now);
        assert_eq!(state(&client).as_deref(), Some(auth_state.as_str()));

        let req = UpdateNwcClientRequest {
            client_nostr_pk: *client.client_nostr_pk(),
            label: None,
            methods: Some(BTreeSet::from([NwcMethod::GetBalance])),
            notification_types: None,
            expires_at: None,
            budget: Default::default(),
            is_revoked: None,
        };
        let info_event = client.info_event.clone();
        client.update(&mut rng, DeployEnv::Dev, &req, now).unwrap();
        assert_ne!(client.info_event, info_event);
        assert_eq!(state(&client).as_deref(), Some(auth_state.as_str()));
    }

    /// A client's info event advertises just its granted methods and
    /// notification types, and the extension specs they can use.
    #[test]
    fn test_info_event_granted_methods() {
        let mut rng = FastRng::from_u64(20261021);
        let now = TimestampMs::from_secs_u32(20261021);
        let info_event = |rng: &mut FastRng, methods, notification_types| {
            let data = NwcClientData {
                label: "test".to_owned(),
                methods,
                notification_types,
                expires_at: None,
                is_revoked: false,
                auth_state: None,
            };
            let (client, _) =
                new_test_client(rng, &test_nwc_master_key(), data, now);
            serde_json::from_slice::<nostr::Event>(&client.info_event).unwrap()
        };
        let tag = |event: &nostr::Event, kind| {
            event
                .tags
                .find(nostr::TagKind::custom(kind))
                .and_then(nostr::Tag::content)
                .map(str::to_owned)
        };
        let extensions = |event: &nostr::Event| tag(event, "extensions");
        let notifications = |event: &nostr::Event| tag(event, "notifications");

        let methods = BTreeSet::from([NwcMethod::MakeInvoice]);
        let event = info_event(&mut rng, methods.clone(), BTreeSet::new());
        assert_eq!(event.content, "make_invoice");
        assert_eq!(extensions(&event).as_deref(), Some("06 08"));
        assert_eq!(notifications(&event), None);

        let notification_types = BTreeSet::from([
            NwcNotificationType::PaymentReceived,
            NwcNotificationType::PaymentSent,
        ]);
        let event = info_event(&mut rng, methods, notification_types);
        assert_eq!(extensions(&event).as_deref(), Some("02 06 08"));
        assert_eq!(
            notifications(&event).as_deref(),
            Some("payment_received payment_sent"),
        );

        let methods = BTreeSet::from([
            NwcMethod::MakeInvoice,
            NwcMethod::ListTransactions,
            NwcMethod::PayKeysend,
        ]);
        let event = info_event(&mut rng, methods, BTreeSet::new());
        assert_eq!(event.content, "make_invoice pay_keysend list_transactions");
        assert_eq!(extensions(&event).as_deref(), Some("04 05 06 08"));
    }

    #[test]
    fn test_to_nwc_client_info() {
        let mut rng = FastRng::from_u64(2025121307);
        let label = "Test Connection".to_string();
        let now = TimestampMs::from_secs_u32(2025121307);
        let (client, _) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data(&label),
            now,
        );

        let info = client.to_nwc_client_info(None);

        assert_eq!(info.label, label);
        assert_eq!(&info.wallet_nostr_pk, client.keys.wallet_nostr_pk());
        assert_eq!(info.created_at, client.created_at);
        assert_eq!(info.updated_at, client.updated_at);
    }

    #[test]
    fn test_to_nwc_client_info_decrypt() {
        let nwc_master_key = test_nwc_master_key();
        let mut rng = FastRng::from_u64(2025121308);
        let master_key = test_vfs_master_key();
        let label = "Test".to_string();
        let now = TimestampMs::from_secs_u32(2025121308);

        let (client, _) =
            new_test_client(&mut rng, &nwc_master_key, test_data(&label), now);

        let keys = nwc_master_key.derive_keys(*client.keys.client_nostr_pk());
        let db_client = DbNwcClient {
            fields: client.encrypt(&mut rng, &master_key),
            created_at: TimestampMs::now(),
            updated_at: TimestampMs::now(),
        };

        let restored = NwcClient::decrypt(&master_key, keys, db_client)
            .expect("Should restore");
        let info = restored.to_nwc_client_info(None);

        assert_eq!(info.label, label);
        assert_eq!(&info.wallet_nostr_pk, restored.keys.wallet_nostr_pk());
        assert_eq!(&info.client_nostr_pk, restored.keys.client_nostr_pk());
    }

    #[test]
    fn test_request_encryption() {
        let mut rng = FastRng::from_u64(2026101301);
        let keys = nostr::Keys::generate_with_rng(&mut rng);
        let mut request = |encryption: Option<&str>, content: &str| {
            let tags = encryption.map(|encryption| {
                let kind = nostr::TagKind::custom("encryption");
                nostr::Tag::custom(kind, [encryption])
            });
            let event = nostr::EventBuilder::new(
                nostr::Kind::WalletConnectRequest,
                content,
            )
            .tags(tags)
            .sign_with_ctx(&SECP256K1, &mut rng, &Instant::now(), &keys)
            .unwrap();
            NwcEncryption::of_request(&event)
        };

        // Real ciphertexts, for the untagged requests
        let (sk, pk) = (keys.secret_key(), &keys.public_key);
        let nip04 = nip04::encrypt(sk, pk, "{}").unwrap();
        let nip44 = nip44::encrypt(sk, pk, "{}", nip44::Version::V2).unwrap();

        use NwcEncryption::*;
        assert_eq!(request(None, &nip04).unwrap(), Nip04);
        assert_eq!(request(None, &nip44).unwrap(), Nip44);
        // Only a `?iv=` right before a 24-char IV counts
        let iv_too_short = format!("{}=", nip04.strip_suffix("==").unwrap());
        assert_eq!(request(None, &iv_too_short).unwrap(), Nip44);
        assert_eq!(request(None, "?iv=").unwrap(), Nip44);
        // A present tag decides
        assert_eq!(request(Some("nip04"), &nip44).unwrap(), Nip04);
        assert_eq!(request(Some("nip44_v2"), &nip04).unwrap(), Nip44);
        request(Some("nip44_v3"), &nip44).unwrap_err();
    }

    /// Each notification is signed and encrypted to the client once per
    /// scheme, as that scheme's kind.
    #[test]
    fn test_build_notifications() {
        let mut rng = FastRng::from_u64(2026111902);
        let now = TimestampMs::from_secs_u32(2026111902);
        let (client, client_keys) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("test"),
            now,
        );
        let client_sk = client_keys.secret_key();
        let wallet_pk = client.keys.wallet_keys.public_key;

        let json = r#"{"notification_type":"payment_received"}"#;
        let [nip44_event, nip04_event] =
            client.build_notifications(&mut rng, json).unwrap();
        for event in [&nip44_event, &nip04_event] {
            event.verify().unwrap();
            assert_eq!(event.pubkey, wallet_pk);
            let p_tags = event.tags.public_keys().collect::<Vec<_>>();
            assert_eq!(p_tags, [&client_keys.public_key]);
        }
        assert_eq!(nip44_event.kind, nostr::Kind::Custom(23197));
        assert_eq!(nip04_event.kind, nostr::Kind::WalletConnectNotification);
        let nip44_json =
            nip44::decrypt(client_sk, &wallet_pk, &nip44_event.content);
        assert_eq!(nip44_json.unwrap(), json);
        let nip04_json =
            nip04::decrypt(client_sk, &wallet_pk, &nip04_event.content);
        assert_eq!(nip04_json.unwrap(), json);
    }

    /// Pins [`NwcClient::MAX_RESPONSE_LEN`] to `nostr`'s limit.
    #[test]
    fn test_max_response_len() {
        let mut rng = FastRng::from_u64(2026103001);
        let now = TimestampMs::from_secs_u32(2026103001);
        let (client, _) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("test"),
            now,
        );
        let mut encrypt = |len| {
            let response = "x".repeat(len);
            client.encrypt_response(&mut rng, NwcEncryption::Nip44, &response)
        };
        encrypt(NwcClient::MAX_RESPONSE_LEN).unwrap();
        encrypt(NwcClient::MAX_RESPONSE_LEN + 1).unwrap_err();
    }

    #[test]
    fn test_request_response_encryption_roundtrip() {
        let mut rng = FastRng::from_u64(2025121309);
        let now = TimestampMs::from_secs_u32(2025121309);
        let (nwc_wallet, client_keys) = new_test_client(
            &mut rng,
            &test_nwc_master_key(),
            test_data("Test Wallet"),
            now,
        );
        let client_sk = client_keys.secret_key();
        let wallet_pk = convert::to_nostr_pk(nwc_wallet.keys.wallet_nostr_pk());

        let request_payload = r#"{"method":"get_info","params":{}}"#;
        let response_payload =
            r#"{"result":{"alias":"test","network":"bitcoin"},"error":null}"#;

        for encryption in [NwcEncryption::Nip04, NwcEncryption::Nip44] {
            // Client encrypts request, wallet service decrypts it
            let encrypted_request = match encryption {
                NwcEncryption::Nip04 =>
                    nip04::encrypt(client_sk, &wallet_pk, request_payload)
                        .unwrap(),
                NwcEncryption::Nip44 => nip44::encrypt(
                    client_sk,
                    &wallet_pk,
                    request_payload,
                    nip44::Version::default(),
                )
                .unwrap(),
            };
            let decrypted_request = nwc_wallet
                .decrypt_request(encryption, encrypted_request)
                .unwrap();
            assert_eq!(decrypted_request, request_payload);

            // Wallet service encrypts response, client decrypts it
            let encrypted_response = nwc_wallet
                .encrypt_response(&mut rng, encryption, response_payload)
                .unwrap();
            let decrypted_response = match encryption {
                NwcEncryption::Nip04 =>
                    nip04::decrypt(client_sk, &wallet_pk, &encrypted_response)
                        .unwrap(),
                NwcEncryption::Nip44 =>
                    nip44::decrypt(client_sk, &wallet_pk, &encrypted_response)
                        .unwrap(),
            };
            assert_eq!(decrypted_response, response_payload);
        }
    }

    /// [`into_nwc_budget`] reports how much of the limit is used, and the
    /// nearest NWC renewal period by ratio to the time between resets.
    #[test]
    fn test_nwc_budget() {
        use CalendarUnit::*;
        use NwcBudgetRenewalPeriod::*;

        let info = |next_reset| BitcoinBudgetInfo {
            limit: sat!(1_000),
            spendable: sat!(400),
            next_reset,
        };
        let expected = NwcBudget {
            used_budget_msat: 600_000,
            total_budget_msat: 1_000_000,
            renews_at_secs: None,
            renewal_period: Never,
        };
        assert_eq!(into_nwc_budget(info(None)), expected);

        // (unit, n, nearest period)
        #[rustfmt::skip]
        let cases = [
            (Day, 1, Daily), (Day, 2, Daily), (Day, 3, Weekly),
            (Day, 14, Weekly), (Day, 15, Monthly),
            (Day, 104, Monthly), (Day, 105, Yearly),
            (Week, 1, Weekly), (Week, 2, Weekly), (Week, 3, Monthly),
            (Week, 14, Monthly), (Week, 15, Yearly),
            (Month, 1, Monthly), (Month, 3, Monthly), (Month, 4, Yearly),
            (Year, 1, Yearly), (Year, 255, Yearly),
        ];
        let at = TimestampMs::from_secs_u32(1_700_000_000);
        for (unit, n, period) in cases {
            let n = NonZeroU8::new(n).unwrap();
            let reset = NextBudgetReset { at, unit, n };
            let budget = into_nwc_budget(info(Some(reset)));
            assert_eq!(budget.renews_at_secs, Some(1_700_000_000));
            assert_eq!(budget.renewal_period, period, "{n} {unit:?}");
        }
    }
}
