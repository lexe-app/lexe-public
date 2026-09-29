use std::{collections::HashSet, sync::Arc};

use anyhow::{Context, bail, ensure};
use bitcoin::{Transaction, address::NetworkUnchecked};
use lexe_api::{
    budget::ClientPk,
    models::command::PayOnchainRequest,
    types::{
        bounded_string::BoundedString,
        payments::{ClientPaymentId, PaymentId, PaymentKind, PaymentRail},
    },
};
use lexe_common::{
    ln::{amount::Amount, hashes::Txid},
    time::TimestampMs,
};
#[cfg(test)]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    esplora::{TxConfQuery, TxConfStatus},
    payments::{PaymentMetadata, PaymentMetadataUpdate, PaymentWithMetadata},
    serde_helpers::consensus_encode_tx,
};

/// The number of confirmations a tx needs to before we consider it final.
pub(crate) const ONCHAIN_CONFIRMATION_THRESHOLD: u32 = 6;

// --- Onchain send --- //

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OnchainSendV2 {
    // compat: Renamed in node-v0.10.5
    #[serde(rename = "cid", alias = "client_payment_id")]
    pub client_payment_id: ClientPaymentId,
    pub txid: Txid,

    pub kind: PaymentKind,

    /// The tx must stay in the payment state machine because its inputs are
    /// used to detect replacement transactions.
    #[serde(with = "consensus_encode_tx")]
    pub tx: Arc<bitcoin::Transaction>,

    pub amount: Amount,
    pub onchain_fee: Amount,

    pub status: OnchainSendStatus,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(Arbitrary, strum::VariantArray))]
pub enum OnchainSendStatus {
    /// (Pending, not broadcasted) The tx has been created and signed but
    /// hasn't been broadcasted yet. The onchain checker rebroadcasts sends
    /// stuck in this state, e.g. if we crashed before broadcasting.
    Created,

    /// (Pending, zeroconf) The tx has been broadcasted and is awaiting its
    /// first confirmation.
    Broadcasted,
    /// (Pending, zeroconf) We broadcasted a RBF replacement or some other
    /// transaction that spends at least one of this transaction's inputs, with
    /// the intention of confirming the newer transaction.
    ReplacementBroadcasted,

    /// (Pending, 1-5 confs) The tx has at least 1 conf, but no greater than 5.
    PartiallyConfirmed,
    /// (Pending, 1-5 confs) At least one of this tx's inputs has been included
    /// in a different tx which has at least 1 conf, but no greater than 5.
    PartiallyReplaced,

    /// (Finalized-Completed, 6+ confs) The tx has 6 or more confirmations.
    FullyConfirmed,
    /// (Finalized-Failed, 6+ confs) At least one of this tx's inputs has been
    /// spent by a different tx which has between 6 or greater confirmations.
    FullyReplaced,
    /// (Finalized-Failed, zeroconf) All of the following are true:
    ///
    /// - This tx has not received a single confirmation.
    /// - We have not detected a replacement tx spending at least one of this
    ///   tx's inputs with 1 or more confirmations.
    /// - It has been at least 14 days since we first created this transaction.
    ///
    /// 14 days is the default `-mempoolexpiry` value in Bitcoin Core. It is
    /// likely that most nodes will have evicted our transaction from their
    /// mempool by now. The signed tx can still be confirmed until one of its
    /// inputs is spent, at which point this becomes `DroppedReplaced`.
    Dropped,
    /// (Finalized-Failed, 6+ confs) At least one input of a `Dropped` tx has
    /// been spent by a different tx which has 6 or more confirmations, so the
    /// tx can no longer be confirmed.
    // compat: Added in node-v0.10.7.
    DroppedReplaced,

    /// (Finalized-Failed, never broadcast) We failed to broadcast a send within
    /// 48 hours of creation, so we gave up. Unlike `Dropped`, the tx never made
    /// it into a mempool. This may be because the tx is unbroadcastable
    /// (e.g. its inputs were spent by another tx), or due to transient issues
    /// reaching the broadcast provider. The signed tx can still be confirmed
    /// until one of its inputs is spent, at which point this becomes
    /// `CanceledReplaced`.
    // compat: Renamed from `cancelled` in node-v0.10.4, lsp-v0.10.5.
    // TODO(max): Remove this if we ever explicitly migrate all persisted data.
    #[serde(alias = "cancelled")]
    Canceled,
    /// (Finalized-Failed, 6+ confs) At least one input of a `Canceled` tx has
    /// been spent by a different tx which has 6 or more confirmations, so the
    /// tx can no longer be confirmed.
    // compat: Added in node-v0.10.7.
    CanceledReplaced,
}

impl OnchainSendV2 {
    // Event sources:
    // - `pay_onchain` API
    // - `wallet::legacy_sweep`
    // - Node auto-withdrawals
    pub fn new(
        tx: Transaction,
        req: PayOnchainRequest,
        kind: PaymentKind,
        onchain_fee: Amount,
        client_pk: Option<ClientPk>,
    ) -> anyhow::Result<PaymentWithMetadata<Self>> {
        kind.expect_rail(PaymentRail::Onchain)?;

        // Destructure to ensure we don't miss any fields.
        let PayOnchainRequest {
            client_payment_id,
            address,
            amount,
            priority,
            personal_note,
            metadata,
            fee_limit: _,
        } = req;
        let personal_note = personal_note.map(BoundedString::into_inner);

        let txid = Txid(tx.compute_txid());
        let os = Self {
            client_payment_id,
            txid,
            kind,
            tx: Arc::new(tx),
            amount,
            onchain_fee,
            status: OnchainSendStatus::Created,
            created_at: None,
            finalized_at: None,
        };

        let (client_pk, nwc_client_pk) =
            PaymentMetadata::client_fields(client_pk);
        let metadata = PaymentMetadata {
            id: os.id(),
            related_ids: HashSet::new(),
            address: Some(Arc::new(address)),
            invoice: None,
            offer: None,
            bolt12_invoice: None,
            client_pk,
            nwc_client_pk,
            payer_name: None,
            message: None,
            personal_note,
            opaque_metadata: metadata,
            priority: Some(priority),
            quantity: None,
            replacement_txid: None,
        };

        Ok(PaymentWithMetadata {
            payment: os,
            metadata,
        })
    }

    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::OnchainSend(self.client_payment_id)
    }

    // Event sources:
    // - `pay_onchain` API
    pub fn broadcasted(&self, broadcasted_txid: &Txid) -> anyhow::Result<Self> {
        use OnchainSendStatus::*;

        ensure!(broadcasted_txid == &self.txid, "Txids don't match");

        match self.status {
            Created => (),
            Broadcasted => warn!("We broadcasted this transaction twice"),
            PartiallyConfirmed => bail!("Tx already has confirmations"),
            ReplacementBroadcasted => bail!("Tx was being replaced"),
            PartiallyReplaced => bail!("Tx already partially replaced"),
            FullyConfirmed | FullyReplaced | Dropped | DroppedReplaced
            | Canceled | CanceledReplaced => bail!("Tx was final"),
        }

        // Everything ok; return a clone with the updated state
        let mut clone = self.clone();
        clone.status = Broadcasted;

        Ok(clone)
    }

    // Event sources:
    // - `PaymentsManager::spawn_onchain_checker` task via
    //   `rebroadcast_created_sends`
    pub(crate) fn cancel(&self, now: TimestampMs) -> anyhow::Result<Self> {
        use OnchainSendStatus::*;

        match self.status {
            Created => (),
            Broadcasted
            | ReplacementBroadcasted
            | PartiallyConfirmed
            | PartiallyReplaced => bail!("Tx was already broadcasted"),
            FullyConfirmed | FullyReplaced | Dropped | DroppedReplaced
            | Canceled | CanceledReplaced => bail!("Tx was final"),
        }

        let mut clone = self.clone();
        clone.status = Canceled;
        clone.finalized_at = Some(now);

        Ok(clone)
    }

    // Event sources:
    // - `PaymentsManager::spawn_onchain_checker` task (via
    //   `check_onchain_confs`)
    pub(crate) fn check_onchain_conf(
        &self,
        conf_status: TxConfStatus,
    ) -> anyhow::Result<(Option<Self>, Option<PaymentMetadataUpdate>)> {
        use OnchainSendStatus::*;

        // Only update if the payment is pending and the conf status is
        // actionable.
        match self.status {
            // A `Created` send may not have been broadcasted yet, and
            // `ZeroConf` / `Dropped` can't disambiguate (in a mempool vs never
            // sent). Acting on them would falsely mark it `Broadcasted`, so we
            // leave it for `PaymentsManager::rebroadcast_created_sends` to
            // actually (re)broadcast. Only `InBestChain` / `HasReplacement`
            // prove it reached the chain.
            Created => match &conf_status {
                TxConfStatus::ZeroConf | TxConfStatus::Dropped => {
                    warn!("Skipping conf status update; awaiting broadcast");
                    return Ok((None, None));
                }
                TxConfStatus::InBestChain { .. }
                | TxConfStatus::HasReplacement { .. } => (),
            },
            Broadcasted
            | PartiallyConfirmed
            | ReplacementBroadcasted
            | PartiallyReplaced => (),
            FullyConfirmed | FullyReplaced | Dropped | DroppedReplaced
            | Canceled | CanceledReplaced => bail!(
                "Tx already finalized; shouldn't have checked for conf status"
            ),
        }

        let new_status = match &conf_status {
            // If zeroconf, retain the current (Pending, zeroconf) state;
            // otherwise, revert to the broadcasted state. It is possible that
            // the `ReplacementBroadcasted` state gets lost due to getting a
            // confirmation from a block that is later reorged, but this should
            // be rare and it doesn't matter; all it affects is UI code.
            TxConfStatus::ZeroConf => match self.status {
                Broadcasted => Broadcasted,
                ReplacementBroadcasted => ReplacementBroadcasted,
                _ => Broadcasted,
            },
            TxConfStatus::InBestChain { confs } =>
                if confs < &ONCHAIN_CONFIRMATION_THRESHOLD {
                    PartiallyConfirmed
                } else {
                    FullyConfirmed
                },
            TxConfStatus::HasReplacement { confs, .. } =>
                if confs < &ONCHAIN_CONFIRMATION_THRESHOLD {
                    PartiallyReplaced
                } else {
                    FullyReplaced
                },
            TxConfStatus::Dropped => Dropped,
        };
        let maybe_replacement_txid = match conf_status {
            TxConfStatus::HasReplacement { rp_txid, .. } => Some(rp_txid),
            _ => None,
        };

        // To prevent redundantly repersisting the same data, return Some(..)
        // only if the state has actually changed.
        if self.status == new_status {
            Ok((None, None))
        } else {
            let mut clone = self.clone();
            clone.status = new_status;

            if matches!(new_status, FullyConfirmed | FullyReplaced | Dropped) {
                clone.finalized_at = Some(TimestampMs::now());
            }

            // Create metadata update if there's a replacement txid
            let maybe_meta_update =
                maybe_replacement_txid.map(|txid| PaymentMetadataUpdate {
                    replacement_txid: Some(Some(txid)),
                    ..Default::default()
                });

            Ok((Some(clone), maybe_meta_update))
        }
    }

    /// Checks whether a `Dropped` or `Canceled` send, whose signed tx can
    /// still be confirmed, has since been replaced or confirmed.
    // Event sources:
    // - `PaymentsManager::check_spendable_failed_onchain_payments`
    pub(crate) fn check_failed_onchain_conf(
        &self,
        conf_status: TxConfStatus,
    ) -> anyhow::Result<(Option<Self>, Option<PaymentMetadataUpdate>)> {
        use OnchainSendStatus::*;

        match self.status {
            Dropped | Canceled => (),
            Created
            | Broadcasted
            | ReplacementBroadcasted
            | PartiallyConfirmed
            | PartiallyReplaced => bail!("Tx hasn't failed"),
            FullyConfirmed | FullyReplaced | DroppedReplaced
            | CanceledReplaced => bail!("Tx can no longer change status"),
        };

        let (new_status, maybe_replacement_txid) = match conf_status {
            // Wait for sufficient confirmations before recording the state
            // transition.
            TxConfStatus::InBestChain { confs }
                if confs < ONCHAIN_CONFIRMATION_THRESHOLD =>
                return Ok((None, None)),
            // Record the state transition once there are enough confirmations,
            // logging a warning, because a `PaymentStatus::Failed` tx changed
            // to `PaymentStatus::Completed`.
            TxConfStatus::InBestChain { confs } => {
                let old_status = self.status.as_str();
                warn!(
                    txid = %self.txid,
                    %confs,
                    "Failed ({old_status}) tx received {} confirmations",
                    ONCHAIN_CONFIRMATION_THRESHOLD,
                );
                (FullyConfirmed, None)
            }
            // Wait for sufficient confirmations before recording the state
            // transition.
            TxConfStatus::HasReplacement { confs, .. }
                if confs < ONCHAIN_CONFIRMATION_THRESHOLD =>
                return Ok((None, None)),
            // Record the state transition once there are enough confirmations
            // on the replacement tx.
            TxConfStatus::HasReplacement { rp_txid, .. } => {
                let new_status = match self.status {
                    Dropped => DroppedReplaced,
                    Canceled => CanceledReplaced,
                    _ => unreachable!(),
                };
                (new_status, Some(rp_txid))
            }
            // Every unconfirmed, unreplaced tx past the mempool expiry is
            // reported as `Dropped`, so this tells us nothing new. Ignore.
            TxConfStatus::Dropped => return Ok((None, None)),
            // `ZeroConf` means the tx is unconfirmed, unreplaced, and younger
            // than the mempool expiry. A `Dropped` send was already past the
            // expiry when it failed, so `Dropped` with `ZeroConf` is a bug. But
            // a `Canceled` send can be any age, so ignore it.
            TxConfStatus::ZeroConf => match self.status {
                Canceled => return Ok((None, None)),
                _ => bail!("Dropped tx is younger than the mempool expiry"),
            },
        };

        let mut clone = self.clone();
        clone.status = new_status;
        if new_status == FullyConfirmed {
            clone.finalized_at = Some(TimestampMs::now());
        }

        let maybe_meta_update =
            maybe_replacement_txid.map(|txid| PaymentMetadataUpdate {
                replacement_txid: Some(Some(txid)),
                ..Default::default()
            });

        Ok((Some(clone), maybe_meta_update))
    }

    pub fn to_tx_conf_query(&self) -> anyhow::Result<TxConfQuery> {
        Ok(TxConfQuery {
            txid: self.txid,
            inputs: self
                .tx
                .input
                .iter()
                .map(|txin| txin.previous_output)
                .collect(),
            created_at: self
                .created_at
                .context(
                    "Payment should have been persisted (which sets created_at)
                     prior to appearing in `pending` map",
                )?
                .into(),
        })
    }
}

// --- Onchain receive --- //

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OnchainReceiveV2 {
    pub txid: Txid,

    pub kind: PaymentKind,

    #[serde(with = "consensus_encode_tx")]
    pub tx: Arc<bitcoin::Transaction>,

    pub amount: Amount,

    pub status: OnchainReceiveStatus,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalized_at: Option<TimestampMs>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(Arbitrary, strum::VariantArray))]
pub enum OnchainReceiveStatus {
    /// (Pending, zeroconf) We detected the inbound tx, but it is still
    /// awaiting its first confirmation.
    Zeroconf,

    /// (Pending, 1-5 confs) The tx has at least 1 conf, but no greater than 5.
    PartiallyConfirmed,
    /// (Pending, 1-5 confs) At least one of this tx's inputs has been included
    /// in a different tx which has at least 1 conf, but no greater than 5.
    PartiallyReplaced,

    /// (Finalized-Completed, 6+ confs) The tx has 6 or more confirmations.
    FullyConfirmed,
    /// (Finalized-Failed, 6+ confs) At least one of this tx's inputs has been
    /// spent by a different tx which has between 6 or greater confirmations.
    FullyReplaced,
    /// (Finalized-Failed, zeroconf) All of the following are true:
    ///
    /// - This tx has not received a single confirmation.
    /// - We have not detected a replacement tx spending at least one of this
    ///   tx's inputs with 1 or more confirmations.
    /// - It has been at least 14 days since we first detected this transaction.
    ///
    /// 14 days is the default `-mempoolexpiry` value in Bitcoin Core. It is
    /// likely that most nodes will have evicted our transaction from their
    /// mempool by now. The tx can still be confirmed until one of its inputs
    /// is spent, at which point this becomes `DroppedReplaced`.
    Dropped,
    /// (Finalized-Failed, 6+ confs) At least one input of a `Dropped` tx has
    /// been spent by a different tx which has 6 or more confirmations, so the
    /// tx can no longer be confirmed.
    // compat: Added in node-v0.10.7.
    DroppedReplaced,
}

impl OnchainReceiveV2 {
    // Event sources:
    // - `PaymentsManager::spawn_onchain_checker` task (via
    //   `check_onchain_receives`)
    pub(crate) fn new(
        tx: Arc<bitcoin::Transaction>,
        kind: PaymentKind,
        amount: Amount,
        address: Option<bitcoin::Address<NetworkUnchecked>>,
    ) -> anyhow::Result<PaymentWithMetadata<Self>> {
        kind.expect_rail(PaymentRail::Onchain)?;

        let txid = Txid(tx.compute_txid());
        let or = Self {
            txid,
            kind,
            tx,
            amount,
            // Start at zeroconf and let the checker update it later.
            status: OnchainReceiveStatus::Zeroconf,
            created_at: None,
            finalized_at: None,
        };

        let metadata = PaymentMetadata {
            address: address.map(Arc::new),
            ..PaymentMetadata::empty(or.id())
        };

        Ok(PaymentWithMetadata {
            payment: or,
            metadata,
        })
    }

    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::OnchainRecv(self.txid)
    }

    /// Event sources:
    /// - `PaymentsManager::spawn_onchain_confs_checker` task (via
    ///   `check_onchain_confs`)
    ///
    /// Returns `Ok((None, None))` if nothing changed.
    pub(crate) fn check_onchain_conf(
        &self,
        conf_status: TxConfStatus,
    ) -> anyhow::Result<(Option<Self>, Option<PaymentMetadataUpdate>)> {
        use OnchainReceiveStatus::*;

        // We'll update our state if and only if the payment is still pending.
        match self.status {
            Zeroconf | PartiallyConfirmed | PartiallyReplaced => (),
            FullyConfirmed | FullyReplaced | Dropped | DroppedReplaced =>
                bail!(
                    "Tx already finalized; shouldn't have checked for conf status"
                ),
        }

        let new_status = match &conf_status {
            TxConfStatus::ZeroConf => Zeroconf,
            TxConfStatus::InBestChain { confs } =>
                if confs < &ONCHAIN_CONFIRMATION_THRESHOLD {
                    PartiallyConfirmed
                } else {
                    FullyConfirmed
                },
            TxConfStatus::HasReplacement { confs, .. } =>
                if confs < &ONCHAIN_CONFIRMATION_THRESHOLD {
                    PartiallyReplaced
                } else {
                    FullyReplaced
                },
            TxConfStatus::Dropped => Dropped,
        };
        let maybe_replacement_txid = match conf_status {
            TxConfStatus::HasReplacement { rp_txid, .. } => Some(rp_txid),
            _ => None,
        };

        // To prevent redundantly repersisting the same data, return Some(..)
        // only if the state has actually changed.
        if self.status == new_status {
            Ok((None, None))
        } else {
            let mut clone = self.clone();
            clone.status = new_status;

            if matches!(new_status, FullyConfirmed | FullyReplaced | Dropped) {
                clone.finalized_at = Some(TimestampMs::now());
            }

            // Create metadata update if there's a replacement txid
            let maybe_meta_update =
                maybe_replacement_txid.map(|txid| PaymentMetadataUpdate {
                    replacement_txid: Some(Some(txid)),
                    ..Default::default()
                });

            Ok((Some(clone), maybe_meta_update))
        }
    }

    /// Checks whether a `Dropped` receive, whose tx can still be confirmed, has
    /// since been replaced or confirmed.
    // Event sources:
    // - `PaymentsManager::check_spendable_failed_onchain_payments`
    pub(crate) fn check_failed_onchain_conf(
        &self,
        conf_status: TxConfStatus,
    ) -> anyhow::Result<(Option<Self>, Option<PaymentMetadataUpdate>)> {
        use OnchainReceiveStatus::*;

        match self.status {
            Dropped => (),
            Zeroconf | PartiallyConfirmed | PartiallyReplaced =>
                bail!("Tx hasn't failed"),
            FullyConfirmed | FullyReplaced | DroppedReplaced =>
                bail!("Tx can no longer change status"),
        };

        let (new_status, maybe_replacement_txid) = match conf_status {
            // Wait for the tx to finalize before recording its confirmation.
            TxConfStatus::InBestChain { confs }
                if confs < ONCHAIN_CONFIRMATION_THRESHOLD =>
                return Ok((None, None)),
            // Record the finalized confirmation, logging a warning: a failed
            // tx was confirmed.
            TxConfStatus::InBestChain { confs } => {
                let old_status = self.status.as_str();
                warn!(
                    txid = %self.txid,
                    %confs,
                    "Failed ({old_status}) tx was confirmed"
                );
                (FullyConfirmed, None)
            }
            // Wait for the replacement to finalize before recording it.
            TxConfStatus::HasReplacement { confs, .. }
                if confs < ONCHAIN_CONFIRMATION_THRESHOLD =>
                return Ok((None, None)),
            // Record the finalized replacement.
            TxConfStatus::HasReplacement { rp_txid, .. } =>
                (DroppedReplaced, Some(rp_txid)),
            // Every unconfirmed, unreplaced tx past the mempool expiry is
            // reported as `Dropped`, so this tells us nothing new. Ignore.
            TxConfStatus::Dropped => return Ok((None, None)),
            // `ZeroConf` means the tx is unconfirmed, unreplaced, and younger
            // than the mempool expiry. A `Dropped` receive was already past
            // the expiry when it failed, so this is a bug.
            TxConfStatus::ZeroConf =>
                bail!("Dropped tx is younger than the mempool expiry"),
        };

        let mut clone = self.clone();
        clone.status = new_status;
        if new_status == FullyConfirmed {
            clone.finalized_at = Some(TimestampMs::now());
        }

        let maybe_meta_update =
            maybe_replacement_txid.map(|txid| PaymentMetadataUpdate {
                replacement_txid: Some(Some(txid)),
                ..Default::default()
            });

        Ok((Some(clone), maybe_meta_update))
    }

    /// This method is called outside of the payments lock, so the data returned
    /// by `TxConfQuery` must be constant.
    pub fn to_tx_conf_query(&self) -> anyhow::Result<TxConfQuery> {
        Ok(TxConfQuery {
            txid: self.txid,
            inputs: self
                .tx
                .input
                .iter()
                .map(|txin| txin.previous_output)
                .collect(),
            created_at: self
                .created_at
                .context(
                    "Payment should have been persisted (which sets created_at) \
                     prior to appearing in `pending` map",
                )?
                .into(),
        })
    }
}

#[cfg(test)]
mod arbitrary_impl {
    use lexe_api::models::command::PayOnchainRequest;
    use lexe_common::test_utils::arbitrary;
    use proptest::{
        arbitrary::{Arbitrary, any},
        option,
        strategy::{BoxedStrategy, Strategy},
    };

    use super::*;

    impl Arbitrary for OnchainSendV2 {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;
        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            let any_tx = arbitrary::any_raw_tx();
            let any_req = any::<PayOnchainRequest>();
            let any_kind = PaymentRail::Onchain.any_child_kind();
            let any_fees = any::<Amount>();
            let any_client_pk = any::<Option<ClientPk>>();
            let any_is_broadcasted = proptest::bool::weighted(0.8);
            // TODO(max): Make optional once payment_encryption_roundtrip tests
            // with PaymentV2 only. Currently must be non-optional because the
            // test exercises v2 → v1 conversion which requires created_at.
            let any_created_at = any::<TimestampMs>();
            let any_conf_status = option::weighted(0.8, any::<TxConfStatus>());

            // Generate valid `OnchainSend` instances by actually running
            // through the state machine.
            (
                any_tx,
                any_req,
                any_kind,
                any_fees,
                any_client_pk,
                any_created_at,
                any_is_broadcasted,
                any_conf_status,
            )
                .prop_map(
                    |(
                        tx,
                        req,
                        kind,
                        fees,
                        client_pk,
                        created_at,
                        is_broadcasted,
                        conf_status,
                    )| {
                        let mut pwm =
                            OnchainSendV2::new(tx, req, kind, fees, client_pk)
                                .expect("Valid kind");
                        // Set created_at for test purposes
                        pwm.payment.created_at = Some(created_at);
                        if !is_broadcasted {
                            return pwm.payment;
                        }
                        let os =
                            pwm.payment.broadcasted(&pwm.payment.txid).unwrap();
                        let mut pwm = PaymentWithMetadata {
                            payment: os,
                            metadata: pwm.metadata,
                        };
                        if let Some(conf_status) = conf_status
                            && let (Some(os2), maybe_meta_update) = pwm
                                .payment
                                .check_onchain_conf(conf_status)
                                .unwrap()
                        {
                            pwm.payment = os2;
                            if let Some(update) = maybe_meta_update {
                                pwm.metadata =
                                    pwm.metadata.apply_update(update);
                            }
                        }
                        pwm.payment
                    },
                )
                .boxed()
        }
    }

    impl Arbitrary for OnchainReceiveV2 {
        type Parameters = ();
        type Strategy = BoxedStrategy<Self>;
        fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
            let any_tx = arbitrary::any_raw_tx();
            let any_kind = PaymentRail::Onchain.any_child_kind();
            let any_amount = any::<Amount>();
            // TODO(max): Make optional once payment_encryption_roundtrip tests
            // with PaymentV2 only. Currently must be non-optional because the
            // test exercises v2 → v1 conversion which requires created_at.
            let any_created_at = any::<TimestampMs>();
            let any_conf_status = option::weighted(0.8, any::<TxConfStatus>());

            // Generate valid `OnchainReceive` instances by actually running
            // through the state machine.
            (
                any_tx,
                any_kind,
                any_amount,
                any_created_at,
                any_conf_status,
            )
                .prop_map(|(tx, kind, amount, created_at, conf_status)| {
                    // Only the payment is kept, so the address is moot.
                    let address = None;
                    let mut orwm = OnchainReceiveV2::new(
                        Arc::new(tx),
                        kind,
                        amount,
                        address,
                    )
                    .expect("Valid kind");
                    // Set created_at for test purposes
                    orwm.payment.created_at = Some(created_at);
                    if let Some(conf_status) = conf_status
                        && let (Some(or_checked), maybe_meta_update) = orwm
                            .payment
                            .check_onchain_conf(conf_status)
                            .unwrap()
                    {
                        orwm.payment = or_checked;
                        if let Some(update) = maybe_meta_update {
                            orwm.metadata = orwm.metadata.apply_update(update);
                        }
                    }
                    orwm.payment
                })
                .boxed()
        }
    }
}

#[cfg(test)]
mod test {
    use lexe_common::test_utils::roundtrip::json_unit_enum_backwards_compat;

    use super::*;

    #[test]
    fn status_json_backwards_compat() {
        let expected_ser = r#"["created","broadcasted","replacement_broadcasted","partially_confirmed","partially_replaced","fully_confirmed","fully_replaced","dropped","dropped_replaced","canceled","canceled_replaced"]"#;
        json_unit_enum_backwards_compat::<OnchainSendStatus>(expected_ser);

        // compat: Data persisted before node-v0.10.4 / lsp-v0.10.5 uses the
        // pre-rename form.
        let old_ser = r#""cancelled""#;
        let status =
            serde_json::from_str::<OnchainSendStatus>(old_ser).unwrap();
        assert_eq!(status, OnchainSendStatus::Canceled);

        let expected_ser = r#"["zeroconf","partially_confirmed","partially_replaced","fully_confirmed","fully_replaced","dropped","dropped_replaced"]"#;
        json_unit_enum_backwards_compat::<OnchainReceiveStatus>(expected_ser);
    }
}
