use std::{collections::BTreeMap, fmt};

#[cfg(test)]
use lexe_common::test_utils::arbitrary;
use lexe_common::{api::MegaId, env::DeployEnv, ln::network::Network};
#[cfg(test)]
use proptest::{arbitrary::any, collection};
#[cfg(test)]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};

use crate::{
    cli::{EnclaveArgs, LspInfo, OAuthConfig},
    types::partners::PartnersInfo,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(Eq, PartialEq, Arbitrary))]
pub struct MegaArgs {
    /// A randomly generated id for this mega node.
    pub mega_id: MegaId,

    /// protocol://host:port of the backend.
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub backend_url: String,

    /// Bearer token for Blockstream's enterprise Esplora, which is skipped
    /// without one.
    // compat: Added in node-v0.10.10.
    #[serde(default)]
    pub blockstream_token: Option<BlockstreamToken>,

    /// Maximum duration for user node leases (in seconds).
    pub lease_lifetime_secs: u64,

    /// Interval at which user nodes should renew their leases (in seconds).
    pub lease_renewal_interval_secs: u64,

    /// info relating to Lexe's LSP.
    pub lsp: LspInfo,

    /// protocol://host:port of the LSP's HTTP server.
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub lsp_url: String,

    /// When set, how long the meganode can remain inactive before it shuts
    /// itself down.
    // Optional since node-v0.9.15; the runner now enforces meganode
    // inactivity itself.
    #[serde(default)]
    pub mega_inactivity_secs: Option<u64>,

    /// When set, how long the meganode can live before it shuts itself down.
    //
    // TODO(phlip9): This is a temporary operational workaround to keep the
    // meganode network graph and scorer from growing too stale until we have
    // proper LSP->meganode sync. Remove once that's implemented.
    pub mega_max_lifetime_secs: Option<u64>,

    /// An estimate of the amount of enclave heap consumed by shared meganode
    /// components such as the network graph, Tokio, connection pools, etc.
    pub memory_overhead: u64,

    /// protocol://host:port of the nostr relay's node API, which nodes push
    /// NWC notifications to. Not the public `wss://` relay URL that NWC
    /// clients connect to. [`None`] disables notifications.
    // compat: Added in node-v0.10.10.
    #[serde(default)]
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    pub nostr_relay_url: Option<String>,

    /// configuration info for Google OAuth2.
    /// Required only if running in staging / prod.
    pub oauth: Option<OAuthConfig>,

    /// Policy information for Lexe partners that user nodes need to know.
    /// Includes data like the revshare schedules.
    pub partners: PartnersInfo,

    /// protocol://host:port of the runner.
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub runner_url: String,

    /// The value to set for `RUST_BACKTRACE`. Does nothing if set to [`None`].
    /// Passed as an arg since envs aren't available in SGX.
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    pub rust_backtrace: Option<String>,

    /// The value to set for `RUST_LOG`. Does nothing if set to [`None`].
    /// Passed as an arg since envs aren't available in SGX.
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    pub rust_log: Option<String>,

    /// the allocatable memory available to this enclave in SGX.
    pub sgx_heap_size: u64,

    /// BDK/LDK sync timeout for user nodes (in seconds).
    ///
    /// Defaults to
    /// [`lexe_common::constants::timeout::usernode::DEFAULT_SYNC_TIMEOUT`].
    // Added in node-v0.9.4
    #[serde(default)]
    pub usernode_sync_timeout_secs: Option<u64>,

    /// The current deploy environment passed to us by Lexe (or someone in
    /// Lexe's cloud). This input should be treated as untrusted.
    pub untrusted_deploy_env: DeployEnv,

    /// Esplora urls which someone in Lexe's infra says we should use.
    /// We'll only use urls contained in our whitelist.
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_vec_simple_string()")
    )]
    pub untrusted_esplora_urls: Vec<String>,

    /// The current deploy network passed to us by Lexe (or someone in
    /// Lexe's cloud). This input should be treated as untrusted.
    pub untrusted_network: Network,

    /// How long the usernode can remain inactive (in seconds) before it gets
    /// evicted by the UserRunner.
    pub user_inactivity_secs: u64,

    /// The # of usernodes that the meganode tries to maintain capacity for.
    /// Users are evicted when remaining memory fits fewer than this amount.
    pub usernode_buffer_slots: usize,

    /// An estimate of the amount of enclave heap consumed by each usernode.
    pub usernode_memory: u64,

    /// VSS providers that receive each usernode's backup updates.
    // compat: Added in node-v0.10.5.
    #[serde(default)]
    #[cfg_attr(
        test,
        proptest(
            strategy = "collection::vec(any::<VssProviderConfig>(), 0..=4)"
        )
    )]
    pub vss_providers: Vec<VssProviderConfig>,
}

/// A bearer token for Blockstream's enterprise Esplora.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(Eq, PartialEq, Arbitrary))]
#[serde(transparent)]
pub struct BlockstreamToken(
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub String,
);

/// Resolved configuration for a VSS backup provider.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(Eq, PartialEq, Arbitrary))]
pub struct VssProviderConfig {
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub name: String,

    /// Complete VSS base URL, including any path prefix.
    #[cfg_attr(test, proptest(strategy = "arbitrary::any_simple_string()"))]
    pub url: String,

    /// Additional provider headers. Values may contain secrets.
    #[serde(default)]
    #[cfg_attr(
        test,
        proptest(strategy = "collection::btree_map(
            arbitrary::any_simple_string(),
            arbitrary::any_string(),
            0..=4,
        )")
    )]
    pub headers: BTreeMap<String, String>,
}

impl EnclaveArgs for MegaArgs {
    const NAME: &str = "mega";
}

// Manual impl to avoid logging the token.
impl fmt::Debug for BlockstreamToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BlockstreamToken(..)")
    }
}

// Manual impl to avoid logging secrets in `headers`.
impl fmt::Debug for VssProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VssProviderConfig")
            .field("name", &self.name)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod test {
    use lexe_common::test_utils::roundtrip;
    use proptest::test_runner::Config;

    use super::*;

    #[test]
    fn node_args_json_string_roundtrip() {
        roundtrip::json_string_custom(
            any::<MegaArgs>(),
            Config::with_cases(10),
        );
    }
}
