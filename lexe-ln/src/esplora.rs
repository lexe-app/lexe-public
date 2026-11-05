use std::{
    cmp,
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, SystemTime},
};

use anyhow::{Context, anyhow, ensure};
use arc_swap::ArcSwap;
use bitcoin::OutPoint;
use esplora_client::{AsyncClient, api::OutputStatus};
use lexe_common::{
    constants,
    ln::{
        hashes::Txid,
        network::Network,
        priority::{ConfirmationPriority, ToNumBlocks},
    },
};
use lexe_tokio::{notify_once::NotifyOnce, task::LxTask};
use lightning::chain::chaininterface::{
    ConfirmationTarget, FEERATE_FLOOR_SATS_PER_KW, FeeEstimator,
};
use reqwest::{
    header::{self, HeaderMap, HeaderValue},
    redirect,
};
use tokio::time;
use tracing::{debug, info, instrument, warn};

/// The interval at which we refresh estimated fee rates.
// Since we want to reduce the number of API calls made to our (external)
// Esplora backend, we set this to a fairly high value of refreshing just once
// an hour. There is a guaranteed refresh at init.
const REFRESH_FEE_ESTIMATES_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The default `-mempoolexpiry` value in Bitcoin Core (14 days). If a
/// transaction is older than this and still hasn't been confirmed, it is
/// likely that most nodes will have evicted this tx from their mempool. Txs
/// which have reached this age should be considered to be dropped.
pub(crate) const BITCOIN_CORE_MEMPOOL_EXPIRY: Duration =
    Duration::from_secs(60 * 60 * 24 * 14);

/// The feerate we fall back to if fee rate lookup fails: 1 sat/vB.
const FALLBACK_FEE_RATE: bitcoin::FeeRate =
    bitcoin::FeeRate::from_sat_per_vb_unchecked(1);

/// The timeout we'll use for requests to our Esplora backends.
pub const ESPLORA_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// How long [`LexeEsplora::init_any`] waits on an Esplora url which has
/// another url to fall back to.
// A user may be waiting on a meganode's boot, and a healthy url responds well
// within this. Left to itself, a failing url can take 10-20s to give up.
const INIT_FALLBACK_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether this Esplora URL is contained in the whitelist for this network.
/// `include_lexe` also allows Lexe-operated mainnet Esplora endpoints.
/// Usernodes should not `include_lexe: true`.
#[inline]
#[must_use]
pub fn url_is_whitelisted(
    esplora_url: &str,
    network: Network,
    include_lexe: bool,
) -> bool {
    match network {
        Network::Mainnet => {
            let whitelist = if !include_lexe {
                constants::MAINNET_ESPLORA_WHITELIST.as_slice()
            } else {
                constants::MAINNET_ESPLORA_WHITELIST_INCLUDING_LEXE.as_slice()
            };
            whitelist.contains(&esplora_url)
        }
        Network::Testnet3 =>
            constants::TESTNET3_ESPLORA_WHITELIST.contains(&esplora_url),
        Network::Testnet4 => todo!("Don't have testnet4 esplora whitelist"),
        Network::Signet => todo!("Don't have a signet esplora whitelist yet"),
        // Regtest can use whatever
        Network::Regtest => true,
    }
}

/// Whether this is Blockstream's enterprise Esplora, which requires a bearer
/// token.
fn url_is_enterprise_blockstream(esplora_url: &str) -> bool {
    [
        constants::MAINNET_ENTERPRISE_BLOCKSTREAM_ESPLORA,
        constants::TESTNET3_ENTERPRISE_BLOCKSTREAM_ESPLORA,
    ]
    .contains(&esplora_url)
}

/// The minimum information about a [`bitcoin::Transaction`] required to query
/// Esplora for if the transaction has been confirmed or replaced.
pub struct TxConfQuery {
    pub txid: Txid,
    pub inputs: Vec<OutPoint>,
    pub created_at: SystemTime,
}

/// The possible confirmation statuses of a given [`bitcoin::Transaction`].
#[cfg_attr(test, derive(Debug, Eq, PartialEq))]
pub enum TxConfStatus {
    /// The tx has not been included in a block, or the containing block has
    /// been orphaned.
    ZeroConf,
    /// The tx has been included in a block, and the containing block is in the
    /// best chain.
    InBestChain {
        /// The number of confirmations this tx has, e.g.:
        /// - Included in chain tip => 1 confirmation
        /// - Included in block with 5 more built on top => 6 confirmations
        confs: u32,
    },
    /// The tx is being replaced; i.e. at least one of its inputs is being
    /// spent by another tx which has at least 1 confirmation.
    HasReplacement {
        /// The number of confirmations that the replacement tx has.
        confs: u32,
        /// The txid of the replacement transaction.
        rp_txid: Txid,
    },
    /// All of the following are true:
    /// (1) The tx was not included in a block in the best chain.
    /// (2) We have not found a replacement tx with >0 confirmations.
    /// (3) The tx has reached the default `-mempoolexpiry` age, and is thus
    ///     likely to have been dropped from most nodes' mempools.
    Dropped,
}

/// Thin wrapper around cached feerate estimates fetched from Esplora.
/// - The cached feerates are periodically updated by [`LexeEsplora`].
/// - Implements [`FeeEstimator`] and provides other useful getters.
pub struct FeeEstimates {
    /// Cached map of conf targets (in number of blocks) to estimated feerates
    /// returned by [`AsyncClient::get_fee_estimates`].
    cached: ArcSwap<BTreeMap<u16, bitcoin::FeeRate>>,
}

impl FeeEstimates {
    /// Initialize from the result of [`AsyncClient::get_fee_estimates`].
    fn from_esplora_result(
        estimates: HashMap<u16, bitcoin::FeeRate>,
    ) -> Arc<Self> {
        let cached = ArcSwap::from_pointee(Self::convert_estimates(estimates));
        Arc::new(Self { cached })
    }

    /// Updates the cached feerate estimates to the given value.
    fn update(&self, estimates: HashMap<u16, bitcoin::FeeRate>) {
        let new_estimates = Self::convert_estimates(estimates);
        self.cached.store(Arc::new(new_estimates));
    }

    /// Convert a target # of blocks into a [`bitcoin::FeeRate`] via a cache
    /// lookup. Since [`bitcoin::FeeRate`] is easily convertible to other units,
    /// this is the core feerate function that others delegate to.
    pub fn num_blocks_to_feerate(&self, num_blocks: u16) -> bitcoin::FeeRate {
        let guarded_estimates = self.cached.load();
        Self::lookup_fee_rate(num_blocks, &guarded_estimates)
    }

    /// Convert a [`ConfirmationPriority`] into a [`bitcoin::FeeRate`].
    pub fn conf_prio_to_feerate(
        &self,
        conf_prio: ConfirmationPriority,
    ) -> bitcoin::FeeRate {
        let num_blocks = conf_prio.to_num_blocks();
        self.num_blocks_to_feerate(num_blocks)
    }

    /// Convert a [`ConfirmationTarget`] into a [`bitcoin::FeeRate`].
    /// This calls into the [`FeeEstimator`] impl, which as of LDK v0.0.118
    /// requires some special post-estimation logic.
    pub fn conf_target_to_feerate(
        &self,
        conf_target: ConfirmationTarget,
    ) -> bitcoin::FeeRate {
        let fee_for_1000_wu =
            self.get_est_sat_per_1000_weight(conf_target) as u64;
        bitcoin::FeeRate::from_sat_per_kwu(fee_for_1000_wu)
    }

    /// A version of [`esplora_client::convert_fee_rate`] which avoids an N *
    /// log(N) Vec sort (and `HashMap` clone) at every feerate lookup by
    /// leveraging a parsed [`BTreeMap`].
    ///
    /// Functionality: Given a desired target number of blocks by which a tx is
    /// confirmed, and the parsed return value of
    /// [`AsyncClient::get_fee_estimates`] which maps [`u16`] conf targets (in
    /// number of blocks) to their estimated feerates, extracts the estimated
    /// feerate whose corresponding target is the largest of all targets less
    /// than or equal to our desired target, or defaults to
    /// [`FALLBACK_FEE_RATE`] if our desired target was lower than the smallest
    /// target with a fee estimate.
    fn lookup_fee_rate(
        num_blocks_target: u16,
        estimates: &BTreeMap<u16, bitcoin::FeeRate>,
    ) -> bitcoin::FeeRate {
        estimates
            .iter()
            .rev()
            .find(|(num_blocks, _)| *num_blocks <= &num_blocks_target)
            .map(|(_, feerate)| *feerate)
            .unwrap_or(FALLBACK_FEE_RATE)
    }

    /// Converts the [`HashMap`] from [`AsyncClient::get_fee_estimates`] into
    /// the [`BTreeMap`] stored by this struct.
    fn convert_estimates(
        estimates: HashMap<u16, bitcoin::FeeRate>,
    ) -> BTreeMap<u16, bitcoin::FeeRate> {
        estimates.into_iter().collect()
    }

    #[cfg(any(test, feature = "test-utils"))]
    pub fn dummy() -> Arc<Self> {
        let estimates =
            esplora_client::sat_per_vbyte_to_feerate(HashMap::from([
                (1, 2.5),
                (3, 2.0),
                (5, 1.5),
                (10, 1.3),
                (20, 1.2),
                (1008, 0.2),
            ]));
        let cached = ArcSwap::from_pointee(Self::convert_estimates(estimates));
        Arc::new(Self { cached })
    }
}

impl FeeEstimator for FeeEstimates {
    fn get_est_sat_per_1000_weight(
        &self,
        conf_target: ConfirmationTarget,
    ) -> u32 {
        // Munge with units to get to sats per 1000 weight unit required by LDK
        let num_blocks = conf_target.to_num_blocks();
        let feerate = self.num_blocks_to_feerate(num_blocks);

        // LDK v0.0.118 introduced changes to `ConfirmationTarget` which require
        // some post-estimation adjustments to the fee rates, which we do here.
        // Our FeeEstimator implementation is based on ldk-node's. More info:
        // https://github.com/lightningdevkit/rust-lightning/releases/tag/v0.0.118
        let adjusted_fee_rate = match conf_target {
            ConfirmationTarget::MinAllowedNonAnchorChannelRemoteFee => {
                let sats_kwu = feerate.to_sat_per_kwu();
                let adjusted_sats_kwu = sats_kwu.saturating_sub(250);
                bitcoin::FeeRate::from_sat_per_kwu(adjusted_sats_kwu)
            }
            _ => feerate,
        };

        // Ensure we don't fall below the minimum feerate required by LDK.
        let feerate_sat_kwu = adjusted_fee_rate.to_sat_per_kwu();
        debug_assert!(feerate_sat_kwu <= u32::MAX as u64, "Feerate overflow");
        cmp::max(feerate_sat_kwu as u32, FEERATE_FLOOR_SATS_PER_KW)
    }
}

pub struct LexeEsplora {
    client: AsyncClient,
    fee_estimates: Arc<FeeEstimates>,
}

impl LexeEsplora {
    /// Try initializing a [`LexeEsplora`] from the given Esplora urls in
    /// priority order, until one succeeds or all fail. Blockstream's
    /// enterprise Esplora is skipped without a `blockstream_token`. A url with
    /// another to fall back to gets `INIT_FALLBACK_TIMEOUT`. If successful,
    /// returns the client, the fee refresher task, and the chosen esplora url.
    pub async fn init_any(
        user_agent: &'static str,
        esplora_urls: Vec<String>,
        blockstream_token: Option<&str>,
        network: Network,
        shutdown: NotifyOnce,
    ) -> anyhow::Result<(Arc<Self>, Arc<FeeEstimates>, LxTask<()>, String)>
    {
        ensure!(!esplora_urls.is_empty(), "No urls provided");

        let bearer_token_for = |url: &str| match (
            url_is_enterprise_blockstream(url),
            blockstream_token,
        ) {
            (false, _) => Ok(None),
            (true, Some(token)) => Ok(Some(token)),
            (true, None) => Err("No Blockstream token"),
        };

        // The last url we can use has nothing to fall back to.
        let last_usable_idx = esplora_urls
            .iter()
            .rposition(|url| bearer_token_for(url).is_ok());

        let mut err_msgs = Vec::new();
        for (idx, url) in esplora_urls.into_iter().enumerate() {
            let bearer_token = match bearer_token_for(&url) {
                Ok(token) => token,
                Err(reason) => {
                    err_msgs.push(format!("({url}, {reason})"));
                    continue;
                }
            };

            info!("Initializing Esplora from url: {url}");
            let init = Self::init(
                user_agent,
                url.clone(),
                bearer_token,
                network,
                shutdown.clone(),
            );
            let init_result = if Some(idx) == last_usable_idx {
                init.await
            } else {
                time::timeout(INIT_FALLBACK_TIMEOUT, init)
                    .await
                    .unwrap_or_else(|_| Err(anyhow!("Timed out")))
            };

            match init_result {
                Ok((client, fee_estimates, task)) => {
                    if !err_msgs.is_empty() {
                        let joined = err_msgs.join(", ");
                        warn!("At least one esplora init failed: [{joined}]");
                    }
                    return Ok((client, fee_estimates, task, url));
                }
                Err(e) => err_msgs.push(format!("({url}, {e:#})")),
            }
        }

        let joined = err_msgs.join("; ");
        Err(anyhow!("LexeEsplora::init_any failed: [{joined}]"))
    }

    /// Initialize a [`LexeEsplora`] client.
    // NOTE: This makes a call to `/fee-estimates` both as a means to
    //
    // 1) Get the initial fee estimates.
    // 2) Check that the Esplora client is configured correctly.
    //
    // [`LexeEsplora::init_any`] relies on (2) to gracefully recover from 'bad'
    // Esplora URLs (which have likely been fixed in a later version).
    //
    // Private so that a bearer token only reaches the url which
    // [`LexeEsplora::init_any`] pairs it with.
    async fn init(
        user_agent: &'static str,
        esplora_url: String,
        bearer_token: Option<&str>,
        network: Network,
        shutdown: NotifyOnce,
    ) -> anyhow::Result<(Arc<Self>, Arc<FeeEstimates>, LxTask<()>)> {
        // WebPKI roots avoid production outages when external Esplora
        // providers change their CA certs.
        let tls_config = lexe_tls_core::external_client_config();

        // LexeEsplora wraps AsyncClient which in turn wraps reqwest::Client.
        let mut builder = reqwest::Client::builder()
            .user_agent(user_agent)
            // Regtest esploras are local or self-hosted; only they may
            // use plain http.
            .https_only(network != Network::Regtest)
            .timeout(ESPLORA_REQUEST_TIMEOUT)
            .use_preconfigured_tls(tls_config);
        if let Some(token) = bearer_token {
            let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
                // This error doesn't contain the token.
                .context("Bearer token is not a valid header value")?;
            auth.set_sensitive(true);
            builder = builder
                .default_headers(HeaderMap::from_iter([(
                    header::AUTHORIZATION,
                    auth,
                )]))
                // A redirect could carry the token to another host.
                .redirect(redirect::Policy::none());
        }
        let reqwest_client = builder
            .build()
            .expect("Failed to build esplora reqwest client");
        let client = AsyncClient::from_client(esplora_url, reqwest_client);

        // Initial cached fee estimates
        let fee_estimates = client
            .get_fee_estimates()
            .await
            .map(FeeEstimates::from_esplora_result)
            .context("Could not fetch initial esplora fee estimates")?;

        let esplora = Arc::new(Self {
            client,
            fee_estimates: fee_estimates.clone(),
        });

        // Spawn refresh fees task
        let task = Self::spawn_refresh_fees_task(esplora.clone(), shutdown);

        Ok((esplora, fee_estimates, task))
    }

    /// Spawns a task that periodically calls [`Self::refresh_fee_estimates`].
    fn spawn_refresh_fees_task(
        esplora: Arc<LexeEsplora>,
        mut shutdown: NotifyOnce,
    ) -> LxTask<()> {
        LxTask::spawn("refresh fees", async move {
            let mut interval = time::interval(REFRESH_FEE_ESTIMATES_INTERVAL);
            // Consume the first tick since fees were refreshed during init
            interval.tick().await;

            loop {
                tokio::select! {
                    _ = interval.tick() => {}
                    () = shutdown.recv() => break,
                }

                let try_refresh = tokio::select! {
                    res = esplora.refresh_fee_estimates() => res,
                    () = shutdown.recv() => break,
                };

                match try_refresh {
                    Ok(()) => debug!("Successfully refreshed feerates."),
                    Err(e) => warn!("Could not refresh feerates: {e:#}"),
                }
            }

            info!("refresh fees task shutting down");
        })
    }

    /// Returns a reference to the underlying [`AsyncClient`].
    pub fn client(&self) -> &AsyncClient {
        &self.client
    }

    /// Returns a reference to the fee estimates.
    pub fn fee_estimates(&self) -> Arc<FeeEstimates> {
        self.fee_estimates.clone()
    }

    /// Refreshes our cached fee estimates.
    async fn refresh_fee_estimates(&self) -> anyhow::Result<()> {
        let estimates = self
            .client
            .get_fee_estimates()
            .await
            .context("Could not update cached Esplora fee estimates")?;

        self.fee_estimates.update(estimates);

        Ok(())
    }

    /// Returns the [`TxConfStatus`]es for a list of [`TxConfQuery`]s.
    #[instrument(skip_all, name = "(get-tx-conf-statuses)")]
    pub async fn get_tx_conf_statuses<'query>(
        &self,
        queries: impl Iterator<Item = &'query TxConfQuery>,
    ) -> anyhow::Result<Vec<TxConfStatus>> {
        let now = SystemTime::now();

        // Get the block height of our best-known chain tip.
        let best_height = self
            .client
            .get_height()
            .await
            .context("Could not fetch block height")?;

        // Concurrently get the tx conf status for all input `TxConfQuery`s,
        // quitting early if any return an error.
        let conf_status_futs = queries
            .map(|query| self.get_tx_conf_status(best_height, now, query));
        let conf_statuses = futures::future::try_join_all(conf_status_futs)
            .await
            .context("Error computing conf statuses")?;

        Ok(conf_statuses)
    }

    /// Given our best block height, determine the confirmation status for a
    /// single [`TxConfQuery`].
    async fn get_tx_conf_status(
        &self,
        best_height: u32,
        now: SystemTime,
        query: &TxConfQuery,
    ) -> anyhow::Result<TxConfStatus> {
        // Fetch the tx status.
        let tx_status = self
            .client
            .get_tx_status(&query.txid.0)
            .await
            .context("Could not fetch tx status")?;

        // This is poorly documented, but the `GET /tx/:txid/status` handler in
        // Blockstream/electrs returns `Some(_)` if and only if (1) the tx has
        // been included in a block, and (2) the block is in the best chain.
        // https://github.com/Blockstream/electrs/blob/adedee15f1fe460398a7045b292604df2161adc0/src/rest.rs#L941
        if let Some(height) = tx_status.block_height {
            // Compute the # of confirmations by subtracting the containing
            // block height from the tip height. An occasional race is ok
            // because the confs checker task will try again later.
            let height_diff = best_height.checked_sub(height).context(
                "Best height wasn't actually the best height, OR \
                we hit a rare (but acceptable) TOCTTOU race",
            )?;

            // Don't forget to count the including block!
            let confs = height_diff + 1;

            return Ok(TxConfStatus::InBestChain { confs });
        }
        // By now, we know that this tx is not in the best chain.
        // Let's see if any of its inputs have been spent by another tx.

        // Fetch the output status for every input.
        let output_status_futs = query.inputs.iter().map(|outpoint| async {
            let output_status = self
                .client
                .get_output_status(&outpoint.txid, outpoint.vout.into())
                .await
                .context("Could not fetch output status")?
                .context("Input tx was not found")?;
            Ok(output_status)
        });
        let output_statuses = futures::future::join_all(output_status_futs)
            .await
            .into_iter()
            .collect::<anyhow::Result<Vec<OutputStatus>>>()?;

        // Map each output to its replacement (`rp_`) txid and # of confs,
        // then find and return the most confirmed of these if one exists.
        let maybe_replacement = output_statuses
            .into_iter()
            .filter_map(|output_status| {
                // Aborts if there was no spending txid.
                let rp_txid = Txid(output_status.txid?);
                // Aborts if there was no tx status for the spending tx.
                let rp_tx_status = output_status.status?;
                // Aborts if the spending tx status had no block height.
                let rp_height = rp_tx_status.block_height?;
                // This underflow is a rare but acceptable race; try again later
                let rp_height_diff = best_height.checked_sub(rp_height)?;
                let rp_confs = rp_height_diff + 1;

                Some((rp_txid, rp_confs))
            })
            .max_by_key(|(_txid, confs)| *confs);
        if let Some((rp_txid, confs)) = maybe_replacement {
            let conf_status = TxConfStatus::HasReplacement { rp_txid, confs };
            return Ok(conf_status);
        }

        // By now, we know (1) the tx is not in the best chain and (2) there is
        // no confirmed replacement for it. Check if it has likely been dropped.
        let tx_age = now
            .duration_since(query.created_at)
            .unwrap_or(Duration::ZERO);
        if tx_age > BITCOIN_CORE_MEMPOOL_EXPIRY {
            return Ok(TxConfStatus::Dropped);
        }

        // The tx is fresh, with no confs or replacements. It is simply 0-conf.
        Ok(TxConfStatus::ZeroConf)
    }

    /// Create a dummy LexeEsplora for testing.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn dummy() -> Arc<Self> {
        let client = esplora_client::Builder::new("")
            .timeout(Duration::from_secs(5))
            .build_async()
            .expect("Failed to build dummy esplora client");
        let fee_estimates = FeeEstimates::dummy();

        Arc::new(Self {
            client,
            fee_estimates,
        })
    }
}

#[cfg(test)]
mod arb {
    use lexe_common::test_utils::arbitrary;
    use proptest::{
        arbitrary::{Arbitrary, any},
        strategy::{BoxedStrategy, Strategy},
    };

    use super::*;

    impl Arbitrary for TxConfStatus {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;
        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            let confs = arbitrary::any_tx_confs();
            let rp_txid = proptest::option::weighted(0.2, any::<Txid>());
            let is_dropped = proptest::bool::weighted(0.2);

            (confs, rp_txid, is_dropped)
                .prop_map(|(confs, rp_txid, is_dropped)| {
                    if confs == 0 {
                        TxConfStatus::ZeroConf
                    } else if let Some(rp_txid) = rp_txid {
                        TxConfStatus::HasReplacement { confs, rp_txid }
                    } else if is_dropped {
                        TxConfStatus::Dropped
                    } else {
                        TxConfStatus::InBestChain { confs }
                    }
                })
                .boxed()
        }
    }
}

#[cfg(all(test, not(target_env = "sgx")))]
mod test {
    use proptest::{arbitrary::any, prop_assert_eq, proptest};

    use super::*;

    /// Check equivalence of our [`FeeEstimates::lookup_fee_rate`]
    /// implementation and [`esplora_client`]'s.
    #[test]
    fn convert_fee_rate_equiv() {
        proptest!(|(
            sat_per_vbyte in any::<HashMap<u16, f64>>(),
            target in any::<u16>(),
        )| {
            let hashmap_estimates =
                esplora_client::sat_per_vbyte_to_feerate(sat_per_vbyte);
            let btreemap_estimates =
                FeeEstimates::convert_estimates(hashmap_estimates.clone());
            let target_usize = usize::from(target);

            let our_feerate_res =
                FeeEstimates::lookup_fee_rate(target, &btreemap_estimates);
            let their_feerate_res =
                esplora_client::convert_fee_rate(target_usize, hashmap_estimates)
                    .unwrap_or(FALLBACK_FEE_RATE);

            prop_assert_eq!(our_feerate_res, their_feerate_res);
        })
    }

    /// Without a token, Blockstream's enterprise Esplora is skipped before any
    /// request is made.
    #[tokio::test]
    async fn init_any_skips_blockstream_without_token() {
        let urls =
            vec![constants::MAINNET_ENTERPRISE_BLOCKSTREAM_ESPLORA.to_owned()];
        let result = LexeEsplora::init_any(
            "lexe-ln-test",
            urls,
            None,
            Network::Mainnet,
            NotifyOnce::new(),
        )
        .await;

        let error = result.err().expect("Init should have failed");
        assert!(format!("{error:#}").contains("No Blockstream token"));
    }

    /// Smoke tests [`LexeEsplora::init_any`] against a real Esplora backend.
    /// Set `$ESPLORA_TEST_URL` to hit a different one. Blockstream's enterprise
    /// Esplora also needs `$ESPLORA_TEST_BLOCKSTREAM_TOKEN`.
    ///
    /// ```bash
    /// $ cargo test -p lexe-ln --lib -- --ignored esplora_init --nocapture
    /// ```
    #[ignore]
    #[tokio::test]
    async fn esplora_init() {
        let url = std::env::var("ESPLORA_TEST_URL").unwrap_or_else(|_| {
            constants::MAINNET_PUBLIC_BLOCKSTREAM_ESPLORA.into()
        });

        let blockstream_token =
            std::env::var("ESPLORA_TEST_BLOCKSTREAM_TOKEN").ok();

        let shutdown = NotifyOnce::new();
        let (_esplora, fee_estimates, task, _url) = LexeEsplora::init_any(
            "lexe-ln-test",
            vec![url],
            blockstream_token.as_deref(),
            Network::Mainnet,
            shutdown.clone(),
        )
        .await
        .expect("Failed to init esplora");

        let feerate = fee_estimates.num_blocks_to_feerate(1);
        println!("1 block => {} sat/vB", feerate.to_sat_per_vb_ceil());

        shutdown.send();
        task.await.expect("Refresh fees task panicked");
    }
}
