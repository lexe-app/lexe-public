use std::{collections::HashSet, sync::Arc};

use anyhow::Context;
use lexe_api::types::payments::{ClientPaymentId, PaymentId, PaymentKind};
#[cfg(test)]
use lexe_common::test_utils::arbitrary;
use lexe_common::{
    ln::{amount::Amount, hashes::Txid, priority::ConfirmationPriority},
    time::TimestampMs,
};
#[cfg(test)]
use proptest::strategy::Strategy;
#[cfg(test)]
use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};

use crate::payments::{
    PaymentMetadata, PaymentWithMetadata,
    onchain::{
        OnchainReceiveStatus, OnchainReceiveV2, OnchainSendStatus,
        OnchainSendV2,
    },
};

// --- Onchain send --- //

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Arbitrary))]
pub struct OnchainSendV1 {
    #[serde(rename = "cid")]
    pub client_payment_id: ClientPaymentId,
    pub txid: Txid,
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_raw_tx().prop_map(Arc::new)")
    )]
    pub tx: Arc<bitcoin::Transaction>,
    /// The txid of the replacement tx, if one exists.
    pub replacement: Option<Txid>,
    pub priority: ConfirmationPriority,
    pub amount: Amount,
    pub fees: Amount,
    pub status: OnchainSendStatus,
    pub created_at: TimestampMs,
    /// An optional personal note for this payment.
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    pub note: Option<String>,
    pub finalized_at: Option<TimestampMs>,
}

impl OnchainSendV1 {
    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::OnchainSend(self.client_payment_id)
    }
}

impl From<OnchainSendV1> for PaymentWithMetadata<OnchainSendV2> {
    fn from(v1: OnchainSendV1) -> Self {
        let id = v1.id();

        let payment = OnchainSendV2 {
            client_payment_id: v1.client_payment_id,
            txid: v1.txid,
            kind: PaymentKind::Onchain,
            tx: v1.tx,
            amount: v1.amount,
            onchain_fee: v1.fees,
            status: v1.status,
            created_at: Some(v1.created_at),
            finalized_at: v1.finalized_at,
        };
        let metadata = PaymentMetadata {
            id,
            related_ids: HashSet::new(),
            address: None, // v1 doesn't store address separately
            invoice: None,
            offer: None,
            bolt12_invoice: None,
            client_pk: None,
            nwc_client_pk: None,
            payer_name: None,
            message: None,
            personal_note: v1.note,
            opaque_metadata: None,
            priority: Some(v1.priority),
            quantity: None,
            replacement_txid: v1.replacement,
        };

        Self { payment, metadata }
    }
}

impl TryFrom<PaymentWithMetadata<OnchainSendV2>> for OnchainSendV1 {
    type Error = anyhow::Error;

    fn try_from(
        pwm: PaymentWithMetadata<OnchainSendV2>,
    ) -> Result<Self, Self::Error> {
        // Intentionally destructure to ensure all fields are considered.
        let OnchainSendV2 {
            client_payment_id,
            txid,
            kind: _,
            tx,
            amount,
            onchain_fee,
            status,
            created_at,
            finalized_at,
        } = pwm.payment;
        let PaymentMetadata {
            id: _,
            related_ids: _,
            address: _,
            invoice: _,
            offer: _,
            bolt12_invoice: _,
            client_pk: _,
            nwc_client_pk: _,
            payer_name: _,
            message: _,
            personal_note: note,
            opaque_metadata: _,
            priority,
            quantity: _,
            replacement_txid: replacement,
        } = pwm.metadata;

        Ok(Self {
            client_payment_id,
            txid,
            tx,
            replacement,
            priority: priority.context("Missing priority")?,
            amount,
            fees: onchain_fee,
            status,
            created_at: created_at.context("Missing created_at")?,
            note,
            finalized_at,
        })
    }
}

// --- Onchain receive --- //

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Arbitrary))]
pub struct OnchainReceiveV1 {
    pub txid: Txid,
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_raw_tx().prop_map(Arc::new)")
    )]
    pub tx: Arc<bitcoin::Transaction>,
    /// The txid of the replacement tx, if one exists.
    pub replacement: Option<Txid>,
    pub amount: Amount,
    pub status: OnchainReceiveStatus,
    pub created_at: TimestampMs,
    /// An optional personal note for this payment. Is set to [`None`] when the
    /// payment is first detected, but the user can add or modify it later.
    #[cfg_attr(
        test,
        proptest(strategy = "arbitrary::any_option_simple_string()")
    )]
    pub note: Option<String>,
    pub finalized_at: Option<TimestampMs>,
}

impl OnchainReceiveV1 {
    #[inline]
    pub fn id(&self) -> PaymentId {
        PaymentId::OnchainRecv(self.txid)
    }
}

impl From<OnchainReceiveV1> for PaymentWithMetadata<OnchainReceiveV2> {
    fn from(v1: OnchainReceiveV1) -> Self {
        let payment = OnchainReceiveV2 {
            txid: v1.txid,
            kind: PaymentKind::Onchain,
            tx: v1.tx,
            amount: v1.amount,
            status: v1.status,
            created_at: Some(v1.created_at),
            finalized_at: v1.finalized_at,
        };
        let metadata = PaymentMetadata {
            id: payment.id(),
            related_ids: HashSet::new(),
            address: None,
            invoice: None,
            offer: None,
            bolt12_invoice: None,
            client_pk: None,
            nwc_client_pk: None,
            payer_name: None,
            message: None,
            personal_note: v1.note,
            opaque_metadata: None,
            priority: None,
            quantity: None,
            replacement_txid: v1.replacement,
        };

        Self { payment, metadata }
    }
}

impl TryFrom<PaymentWithMetadata<OnchainReceiveV2>> for OnchainReceiveV1 {
    type Error = anyhow::Error;

    fn try_from(
        pwm: PaymentWithMetadata<OnchainReceiveV2>,
    ) -> Result<Self, Self::Error> {
        // Intentionally destructure to ensure all fields are considered.
        let OnchainReceiveV2 {
            txid,
            kind: _,
            tx,
            amount,
            status,
            created_at,
            finalized_at,
        } = pwm.payment;

        Ok(Self {
            txid,
            tx,
            replacement: pwm.metadata.replacement_txid,
            amount,
            status,
            created_at: created_at.context("Missing created_at")?,
            note: pwm.metadata.personal_note,
            finalized_at,
        })
    }
}
