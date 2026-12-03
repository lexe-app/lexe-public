//! Timeout constants, organized into nested modules named after the API trait,
//! service, or struct whose timeouts it holds.
//!
//! `const_assert!`s are used to enforce our timeout hierarchies; e.g. each
//! timeout along a request chain must be shorter than the one enclosing it.
//!
//! Principles for tuning:
//!
//! - When a timeout increase is needed: prefer to raise the timeout for a
//!   specific server or client method that needs it, rather than the global
//!   default.
//! - Be careful when decreasing timeouts baked into enclave programs - if it
//!   cannot be overridden via CLI, there is no way to backtrack if the decrease
//!   was too aggressive. Wire through a CLI arg before decreasing the timeout.

use std::time::Duration;

use lexe_std::const_assert;

/// The minimum tolerance every service should have for transient errors caused
/// by restarts of this service's dependencies.
///
/// Notably, channel manager and channel monitor persists will try for up to
/// this long before initiating a node shutdown.
pub const TRANSIENT_ERROR_TOLERANCE: Duration = Duration::from_secs(30);

/// A rough bound on how long `compute_max_flow_to_recipient` runs at its 10
/// iterations, from prod samples. It has no deadline of its own.
pub const MAX_FLOW_ESTIMATE: Duration = Duration::from_secs(30);

/// Defaults for Lexe API servers.
pub mod server {
    use super::*;

    /// The grace period passed to `axum_server::Handle::graceful_shutdown`
    /// during which new connections are refused and we wait for existing
    /// connections to terminate before initiating a hard shutdown.
    pub const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(3);

    /// The maximum time we'll wait for a server to complete shutdown.
    pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

    /// The default maximum time a server can spend handling a request.
    pub const DEFAULT_HANDLER_TIMEOUT: Duration = Duration::from_secs(25);

    const_assert!(SHUTDOWN_TIMEOUT.as_secs() > SHUTDOWN_GRACE_PERIOD.as_secs());
}

/// Defaults for Lexe `RestClient`s.
pub mod client {
    use super::*;

    /// The default request timeout for Lexe `RestClient`s.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

    const_assert!(
        DEFAULT_TIMEOUT.as_secs() > server::DEFAULT_HANDLER_TIMEOUT.as_secs()
    );
}

/// Timeouts for `UserNode`s.
pub mod usernode {
    use super::*;

    /// Default sync timeout for user nodes (BDK/LDK sync).
    //
    // (2026-07-24): 30s -> 15s. The const was created at 30s despite 15s being
    // the documented default; prod doesn't override it.
    pub const DEFAULT_SYNC_TIMEOUT: Duration = Duration::from_secs(15);

    /// The amount of time user node tasks have to finish after a graceful
    /// shutdown signal is received before the task is forced to exit.
    pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(35);

    // The meganode's `run_user` handler (bounded by the default
    // `server::DEFAULT_HANDLER_TIMEOUT`) blocks on the usernode's boot sync
    // before responding.
    const_assert!(
        DEFAULT_SYNC_TIMEOUT.as_secs()
            < server::DEFAULT_HANDLER_TIMEOUT.as_secs()
    );
    const_assert!(
        SHUTDOWN_TIMEOUT.as_secs() > server::SHUTDOWN_TIMEOUT.as_secs()
    );
    // A shutting-down node must still afford a full critical-persist attempt.
    const_assert!(
        TRANSIENT_ERROR_TOLERANCE.as_secs() < SHUTDOWN_TIMEOUT.as_secs()
    );
}

/// Timeouts for in-enclave `UserRunner`.
pub mod userrunner {
    use super::*;

    /// The amount of time the user runner has to finish after a graceful
    /// shutdown signal is received before the program is forced to exit.
    pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(37);

    const_assert!(
        SHUTDOWN_TIMEOUT.as_secs() > usernode::SHUTDOWN_TIMEOUT.as_secs()
    );
}

/// Lifetimes and renewal policy for leases.
///
/// A lease holder must be fully shut down before its lease expires. Renewal
/// failure is detected at latest `interval + RENEW_ROUND_BUDGET` after the
/// last successful renewal, so each holder `const_assert!`s that this
/// detection latency plus its drain time fits within its lease lifetime.
pub mod lease {
    use super::*;

    /// The total time budget for a lease renewal round.
    pub const RENEW_ROUND_BUDGET: Duration = Duration::from_secs(10);

    /// The timeout for a single lease request: an acquire, a release, or
    /// one renewal attempt.
    pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
}

/// Timeouts for `UserNodeProvisionApi` (User -> Node).
pub mod user_node_provision_api {
    use super::*;

    /// `NodeClient`'s request timeout for provisioning. Generous because the
    /// provision handler does the Google Drive OAuth exchange and GVFS setup.
    pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(30);

    const_assert!(
        CLIENT_TIMEOUT.as_secs() > server::DEFAULT_HANDLER_TIMEOUT.as_secs()
    );
}

/// Timeouts for `OffersHandler`, which fetches BOLT12 invoices.
pub mod offers_handler {
    use super::*;

    /// How long `fetch_invoice` waits for the payee's invoice.
    pub const FETCH_INVOICE_TIMEOUT: Duration = Duration::from_secs(15);

    // `[preflight_]pay_offer` may fetch the invoice, then compute `max_flow`.
    const_assert!(
        FETCH_INVOICE_TIMEOUT.as_secs() + MAX_FLOW_ESTIMATE.as_secs()
            < user_node_run_api::SERVER_HANDLER_TIMEOUT.as_secs()
    );
    // `pay_offer`'s payment wait starts before it fetches the invoice.
    const_assert!(
        FETCH_INVOICE_TIMEOUT.as_secs()
            < user_node_run_api::MAX_PAYMENT_WAIT.as_secs()
    );
}

/// Timeouts for `UserNodeRunApi` (User -> Node).
pub mod user_node_run_api {
    use super::*;

    /// Handling timeout for the node's user-facing server. Generous because
    /// `[preflight_]pay_{invoice,offer}` may compute `max_flow` (see
    /// [`MAX_FLOW_ESTIMATE`]) before failing, and `pay_{invoice,offer}` may
    /// wait for their payment to finalize.
    pub const SERVER_HANDLER_TIMEOUT: Duration = Duration::from_secs(60);

    /// The longest `pay_{invoice,offer}` wait for their payment to finalize,
    /// measured from when the node or LSP starts paying.
    pub const MAX_PAYMENT_WAIT: Duration = Duration::from_secs(55);

    const_assert!(
        MAX_PAYMENT_WAIT.as_secs() < SERVER_HANDLER_TIMEOUT.as_secs()
    );

    /// Timeouts for `pay_{invoice,offer}` and `pay_offer_preflight`, which
    /// may fetch the payee's invoice, compute `max_flow`, or wait for their
    /// payment to finalize.
    pub mod pay {
        use super::*;

        /// Client timeout for `pay_{invoice,offer}` and `pay_offer_preflight`.
        pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(75);

        /// The `wait_timeout` clients pass to `pay_{invoice,offer}`. The
        /// client timeout also covers the gateway first running a cold node,
        /// which the runner's `run_user` handler bounds.
        pub const CLIENT_WAIT: Duration = Duration::from_secs(30);

        const_assert!(
            CLIENT_TIMEOUT.as_secs()
                > user_node_run_api::SERVER_HANDLER_TIMEOUT.as_secs()
        );
        const_assert!(
            server::DEFAULT_HANDLER_TIMEOUT.as_secs() + CLIENT_WAIT.as_secs()
                < CLIENT_TIMEOUT.as_secs()
        );
        const_assert!(
            server::DEFAULT_HANDLER_TIMEOUT.as_secs()
                + offers_handler::FETCH_INVOICE_TIMEOUT.as_secs()
                + MAX_FLOW_ESTIMATE.as_secs()
                < CLIENT_TIMEOUT.as_secs()
        );
    }

    /// Timeouts for endpoints which may compute `max_flow`.
    pub mod max_flow {
        use super::*;

        /// Client timeout for endpoints which may compute `max_flow`.
        pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(62);

        const_assert!(
            CLIENT_TIMEOUT.as_secs()
                > user_node_run_api::SERVER_HANDLER_TIMEOUT.as_secs()
        );
    }
}

/// Timeouts for `LexeNodeRunApi` (Lexe -> Node).
pub mod lexe_node_run_api {
    use super::*;

    /// Handling timeout for the node's lexe router. Generous because
    /// `nwc_request` may pay an invoice; see [`user_node_run_api`].
    pub const SERVER_HANDLER_TIMEOUT: Duration =
        user_node_run_api::SERVER_HANDLER_TIMEOUT;

    /// Timeouts for `nwc_request`, which may pay an invoice.
    pub mod nwc_request {
        use super::*;

        /// Client timeout for `nwc_request`.
        pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(62);

        const_assert!(
            CLIENT_TIMEOUT.as_secs()
                > lexe_node_run_api::SERVER_HANDLER_TIMEOUT.as_secs()
        );
    }
}
