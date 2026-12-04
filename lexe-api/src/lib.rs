//! Crate containing Lexe API types, definitions, client/server utils, TLS.

/// Make all of [`lexe_api_core`] available under [`lexe_api`].
///
/// NOTE: Any crates which can depend on `lexe_api_core` directly (without
/// `lexe-api`) should do so to avoid [`lexe_api`] dependencies.
pub use lexe_api_core::*;

/// Bearer auth and User Signup.
pub mod auth;
/// Credentials (root seed / revocable client) used to control a Lexe wallet.
pub mod credentials;
/// A client and helpers that enforce common REST semantics across Lexe crates.
pub mod rest;
/// Revocable client types, and the handle to the `RevocableClients` store.
pub mod revocable_clients;
/// Webserver utilities.
pub mod server;
/// TLS acceptor wrapper for injecting client certs into server-side handlers.
pub mod tls_acceptor;
/// API tracing utilities for both client and server.
pub mod trace;

/// Feature-gated test utilities that can be shared across crate boundaries.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_utils;
