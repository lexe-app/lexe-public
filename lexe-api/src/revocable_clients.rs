use std::sync::{Arc, RwLock, RwLockReadGuard};

use lexe_common::{
    api::revocable_clients::{GetRevocableClientStatus, RevocableClientStatus},
    time::TimestampMs,
};
use lexe_crypto::ed25519;

/// The crate root has `pub use lexe_api_core::*`, but this file's module
/// shadows the `revocable_clients` module which that glob brings in. So
/// re-export `lexe_api_core::revocable_clients` here.
/// Wrapped in a module so `rustfmt` doesn't merge it with regular imports.
mod reexports {
    pub use lexe_api_core::revocable_clients::*;
}
pub use reexports::*;

/// Trait to access a [`RevocableClientsHandle`].
//
// Required only to decouple the shared `VerifiedClientAuthorization` request
// extractor from a concrete `RouterState`.
pub trait ListRevocableClientsHandle {
    fn list_revocable_clients_handle(&self) -> &RevocableClientsHandle;
}

impl<T: ListRevocableClientsHandle + ?Sized> ListRevocableClientsHandle
    for Arc<T>
{
    fn list_revocable_clients_handle(&self) -> &RevocableClientsHandle {
        (**self).list_revocable_clients_handle()
    }
}

/// The [`RevocableClients`] store behind its locks. Share via
/// `Arc<RevocableClientsHandle>`.
#[derive(Debug)]
pub struct RevocableClientsHandle {
    /// The in-memory store. The TLS client cert verifier reads it and cannot
    /// await, so its lock is sync.
    clients: RwLock<RevocableClients>,
    /// A writer cannot hold the sync lock on `clients` across its persist, so
    /// it holds this lock across the whole write instead.
    persist_lock: tokio::sync::Mutex<()>,
}

impl RevocableClientsHandle {
    pub fn new(clients: RevocableClients) -> Self {
        Self {
            clients: RwLock::new(clients),
            persist_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn read(&self) -> RwLockReadGuard<'_, RevocableClients> {
        self.clients.read().unwrap()
    }

    /// Take the persist lock. The guard gives access to the store's `RwLock`
    /// through [`clients`](RevocableClientsPersistGuard::clients).
    pub async fn persist_lock(&self) -> RevocableClientsPersistGuard<'_> {
        let guard = self.persist_lock.lock().await;
        RevocableClientsPersistGuard {
            clients: &self.clients,
            _guard: guard,
        }
    }
}

/// Holds a [`RevocableClientsHandle`]'s persist lock, and is the only way to
/// write the store.
pub struct RevocableClientsPersistGuard<'a> {
    clients: &'a RwLock<RevocableClients>,
    _guard: tokio::sync::MutexGuard<'a, ()>,
}

impl RevocableClientsPersistGuard<'_> {
    pub fn clients(&self) -> &RwLock<RevocableClients> {
        self.clients
    }
}

impl GetRevocableClientStatus for RevocableClientsHandle {
    fn get_client_status(
        &self,
        client_pk: &ed25519::PublicKey,
        now: TimestampMs,
    ) -> Option<RevocableClientStatus> {
        self.read().client_status(client_pk, now)
    }
}
