use std::{fmt, str::FromStr};

use anyhow::{Context, anyhow, ensure};
use bech32::{
    EncodeError, Hrp, NoChecksum, primitives::decode::CheckedHrpstring,
};
use lexe_common::time::TimestampMs;
use lexe_serde::base64_or_bytes::FromBase64;
use lexe_std::const_assert_mem_size;
use lightning::{
    offers::invoice::Bolt12Invoice as LdkBolt12Invoice, util::ser::Writeable,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::types::payments::PaymentHash;

/// A BOLT12 invoice, sent by the payee in response to an invoice request for
/// an [`Offer`].
///
/// Encoded as bech32 with the `lni` HRP, as offers use `lno`. BOLT12 doesn't
/// standardize a string encoding for invoices; this is the de-facto one.
///
/// [`Offer`]: super::offer::Offer
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bolt12Invoice(pub LdkBolt12Invoice);

const_assert_mem_size!(Bolt12Invoice, 1616);

impl Bolt12Invoice {
    const HRP: Hrp = Hrp::parse_unchecked("lni");

    #[inline]
    pub fn payment_hash(&self) -> PaymentHash {
        PaymentHash::from(self.0.payment_hash())
    }

    #[inline]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.encode()
    }

    pub fn saturating_expires_at(&self) -> TimestampMs {
        let expires_at =
            self.0.created_at().saturating_add(self.0.relative_expiry());
        TimestampMs::try_from(expires_at).unwrap_or(TimestampMs::MAX)
    }
}

impl From<LdkBolt12Invoice> for Bolt12Invoice {
    #[inline]
    fn from(value: LdkBolt12Invoice) -> Self {
        Self(value)
    }
}

impl TryFrom<Vec<u8>> for Bolt12Invoice {
    type Error = anyhow::Error;

    fn try_from(bytes: Vec<u8>) -> anyhow::Result<Self> {
        LdkBolt12Invoice::try_from(bytes)
            .map(Self)
            // `Bolt12ParseError` doesn't impl `Display`.
            .map_err(|e| anyhow!("Invalid BOLT12 invoice: {e:?}"))
    }
}

// Mirrors LDK's `Bech32Encode` for offers, which LDK doesn't expose.
impl fmt::Display for Bolt12Invoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        bech32::encode_to_fmt::<NoChecksum, _>(f, Self::HRP, &self.to_bytes())
            .map_err(|e| match e {
                EncodeError::Fmt(e) => e,
                _ => fmt::Error,
            })
    }
}

impl FromStr for Bolt12Invoice {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        let parsed =
            CheckedHrpstring::new::<NoChecksum>(s).context("Invalid bech32")?;
        ensure!(parsed.hrp() == Self::HRP, "Not a BOLT12 invoice");
        parsed
            .validate_segwit_padding()
            .context("Invalid bech32 padding")?;
        Self::try_from(parsed.byte_iter().collect::<Vec<u8>>())
    }
}

impl Serialize for Bolt12Invoice {
    fn serialize<S: Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Bolt12Invoice {
    fn deserialize<D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;

        // compat: nodes v0.10.10 and earlier persisted invoices as base64.
        let is_bech32 =
            s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("lni1"));
        if !is_bech32 {
            let bytes =
                Vec::<u8>::from_base64(&s).map_err(de::Error::custom)?;
            return Self::try_from(bytes).map_err(de::Error::custom);
        }

        Self::from_str(&s).map_err(de::Error::custom)
    }
}

#[cfg(any(test, feature = "test-utils"))]
pub(crate) mod arb {
    use std::{ops::RangeInclusive, time::Duration};

    use bitcoin::secp256k1::{Keypair, PublicKey};
    use lexe_common::{
        ln::amount::Amount, rng::FastRngDerefHack, root_seed::RootSeed,
        secp256k1_ctx::SECP256K1, test_utils::arbitrary,
    };
    use lexe_crypto::rng::{FastRng, RngExt};
    use lightning::{
        blinded_path::{
            BlindedHop,
            payment::{BlindedPayInfo, BlindedPaymentPath},
        },
        ln::{channelmanager::PaymentId, inbound_payment::ExpandedKey},
        offers::{
            invoice::UnsignedBolt12Invoice,
            invoice_request::InvoiceRequestVerifiedFromOffer, nonce::Nonce,
            offer::Offer as LdkOffer,
        },
        onion_message::dns_resolution::HumanReadableName,
        types::{
            features::BlindedHopFeatures,
            payment::{PaymentHash, PaymentPreimage},
        },
    };
    use proptest::{
        arbitrary::{Arbitrary, any, any_with},
        collection, option,
        strategy::{BoxedStrategy, Just, Strategy},
    };

    use super::*;
    use crate::types::offer::{Offer, arb::OfferParams};

    /// [`proptest`] parameters for generating a [`Bolt12Invoice`].
    #[derive(Default)]
    pub struct Bolt12InvoiceParams {
        /// The preimage of the invoice's payment hash.
        ///
        /// If not given, an arbitrary preimage is generated.
        pub payment_preimage: Option<PaymentPreimage>,
        /// The payer's key material and payment id, which together re-derive
        /// the payer signing key. Needed to build a `PayerProof` for the
        /// generated invoice.
        ///
        /// If not given, arbitrary key material is generated.
        pub payer_keys: Option<(ExpandedKey, PaymentId)>,
    }

    impl Arbitrary for Bolt12Invoice {
        type Parameters = Bolt12InvoiceParams;
        type Strategy = BoxedStrategy<Self>;

        fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
            let Bolt12InvoiceParams {
                payment_preimage,
                payer_keys,
            } = args;
            any::<FastRng>()
                .prop_flat_map(move |mut rng| {
                    // Generate an arbitrary offer using our own root_seed and
                    // key materials
                    let root_seed = RootSeed::from_rng(&mut rng);
                    let payee_node_keypair = root_seed.derive_node_key_pair();
                    let payee_nonce = Nonce::from_entropy_source(
                        FastRngDerefHack::from_rng(&mut rng),
                    );
                    let payee_expanded_key = ExpandedKey::new(rng.gen_bytes());
                    let is_derived = rng.gen_boolean();
                    let derived_keys = Some(
                        is_derived.then_some((payee_nonce, payee_expanded_key)),
                    );
                    let params = OfferParams {
                        root_seed: Some(root_seed),
                        derived_keys,
                    };
                    (
                        // Caller-injected params
                        Just(payment_preimage),
                        Just(payer_keys),
                        // Offer params
                        Just(rng),
                        Just(payee_node_keypair),
                        Just(payee_nonce),
                        Just(payee_expanded_key),
                        any_with::<Offer>(params).prop_map(|offer| offer.0),
                        // Invoice params
                        any::<Amount>(),
                        option::of(any_hrn()),
                        arbitrary::any_option_string(),
                        arbitrary::any_duration_secs(),
                    )
                })
                .prop_map(
                    |(
                        payment_preimage,
                        payer_keys,
                        rng,
                        payee_node_keypair,
                        payee_nonce,
                        payee_expanded_key,
                        offer,
                        amount,
                        hrn,
                        payer_note,
                        created_at,
                    )| {
                        gen_bolt12_invoice(
                            payment_preimage,
                            payer_keys,
                            rng,
                            payee_node_keypair,
                            payee_nonce,
                            payee_expanded_key,
                            offer,
                            amount,
                            hrn,
                            payer_note,
                            created_at,
                        )
                    },
                )
                .boxed()
        }
    }

    /// To create and sign a BOLT12 invoice in LDK:
    /// 1. Create an LDK [`Offer`]
    /// 2. [`Offer::request_invoice`] yields [`InvoiceRequest`]
    /// 3. [`InvoiceRequest::respond_with_no_std`] yields
    ///    [`UnsignedBolt12Invoice`]
    /// 4. [`UnsignedBolt12Invoice::sign`] yields [`Bolt12Invoice`]
    ///
    /// [`Offer`]: lightning::offers::offer::Offer
    /// [`Offer::request_invoice`]: lightning::offers::offer::Offer::request_invoice
    /// [`InvoiceRequest`]: lightning::offers::invoice_request::InvoiceRequest
    /// [`InvoiceRequest::respond_with_no_std`]: lightning::offers::invoice_request::InvoiceRequest::respond_with_no_std
    /// [`Bolt12Invoice`]: lightning::offers::invoice::Bolt12Invoice
    fn gen_bolt12_invoice(
        payment_preimage: Option<PaymentPreimage>,
        payer_keys: Option<(ExpandedKey, PaymentId)>,
        mut rng: FastRng,
        payee_node_keypair: Keypair,
        payee_nonce: Nonce,
        payee_expanded_key: ExpandedKey,
        offer: LdkOffer,
        amount: Amount,
        hrn: Option<HumanReadableName>,
        payer_note: Option<String>,
        created_at: Duration,
    ) -> Bolt12Invoice {
        // --- Build invoice request from offer --- //

        let payer_nonce =
            Nonce::from_entropy_source(FastRngDerefHack::from_rng(&mut rng));
        let (payer_expanded_key, payment_id) =
            payer_keys.unwrap_or_else(|| {
                let expanded_key = ExpandedKey::new(rng.gen_bytes());
                let id = PaymentId(rng.gen_bytes());
                (expanded_key, id)
            });

        let mut request = offer
            .request_invoice(
                &payer_expanded_key,
                payer_nonce,
                &SECP256K1,
                payment_id,
            )
            .expect("Failed to build invoice request");

        let chains = offer.chains();
        let chain = chains[rng.gen_range_usize(0..chains.len())];
        let network = bitcoin::Network::try_from(chain)
            .expect("Offer supports an unknown chain");
        request = request
            .chain(network)
            .expect("Failed to set invoice request chain");

        if offer.amount().is_none() {
            // The payer cannot pay a 0 amount.
            let amount_msats = amount.msat().max(1);
            request = request
                .amount_msats(amount_msats)
                .expect("Failed to set invoice request amount");
        }
        if offer.expects_quantity() {
            request = request
                .quantity(1)
                .expect("Failed to set invoice request quantity");
        }
        if let Some(hrn) = hrn {
            request = request.sourced_from_human_readable_name(hrn);
        }
        if let Some(payer_note) = payer_note {
            request = request.payer_note(payer_note);
        }
        let request = request
            .build_and_sign()
            .expect("Failed to sign invoice request");

        // --- Build invoice from invoice request --- //

        let num_paths = rng.gen_range_u32(1..4);
        let payment_paths = (0..num_paths)
            .map(|id| payment_path(payee_node_keypair.public_key(), id))
            .collect::<Vec<_>>();
        let payment_preimage = payment_preimage
            .unwrap_or_else(|| PaymentPreimage(rng.gen_bytes()));
        let payment_hash = PaymentHash::from(payment_preimage);
        // The invoice uses a different key based on how the `Offer` was built.
        // See `OfferBuilder::deriving_signing_pubkey` docs for details.
        //
        // In practice, LDK signs with either the payee's node keys or a
        // per-offer derived key, so we match on `verify_using_recipient_data`
        // to find out which one this offer calls for.
        let verified = request.clone().verify_using_recipient_data(
            payee_nonce,
            &payee_expanded_key,
            &SECP256K1,
        );
        let invoice = match verified {
            // Case: The offer's signing pubkey was derived from our key
            //       material, so LDK signs with the keys it re-derived.
            Ok(InvoiceRequestVerifiedFromOffer::DerivedKeys(verified)) =>
                verified
                    .respond_using_derived_keys_no_std(
                        payment_paths,
                        payment_hash,
                        created_at,
                    )
                    .expect("Failed to respond to invoice request")
                    .build_and_sign(&SECP256K1)
                    .expect("Failed to sign invoice"),
            // Case: Should be unreachable from `verify_using_recipient_data`.
            Ok(InvoiceRequestVerifiedFromOffer::ExplicitKeys(_)) =>
                panic!("Expected recipient data to verify to derived keys"),
            // Case: Failed to verify using recipient data, meaning the signing
            //       pubkey was set to the `node_pk`.
            Err(()) => {
                let unsigned_invoice = request
                    .respond_with_no_std(
                        payment_paths,
                        payment_hash,
                        created_at,
                    )
                    .expect("Failed to respond to invoice request")
                    .build()
                    .expect("Failed to build invoice");
                // Verify that we are signing with the issuer signing pubkey.
                assert_eq!(
                    unsigned_invoice.signing_pubkey(),
                    payee_node_keypair.public_key(),
                );
                unsigned_invoice
                    .sign(|invoice: &UnsignedBolt12Invoice| {
                        let digest = invoice.as_ref().as_digest();
                        Ok(SECP256K1.sign_schnorr_no_aux_rand(
                            digest,
                            &payee_node_keypair,
                        ))
                    })
                    .expect("Failed to sign invoice")
            }
        };

        Bolt12Invoice(invoice)
    }

    /// A BIP 353 name, e.g. `satoshi@lexe.app`. Each dot-separated label must
    /// be a non-empty, valid hostname of at most 63 characters.
    fn any_hrn() -> impl Strategy<Value = HumanReadableName> {
        static LABEL_CHARS: &[RangeInclusive<char>] = &['0'..='9', 'a'..='z'];
        let any_label = || {
            collection::vec(proptest::char::ranges(LABEL_CHARS.into()), 1..=16)
                .prop_map(String::from_iter)
        };

        (any_label(), any_label(), any_label()).prop_map(
            |(user, domain, tld)| {
                HumanReadableName::new(&user, &format!("{domain}.{tld}"))
                    .expect("Generated an invalid human readable name")
            },
        )
    }

    /// A dummy blinded path, distinct for each `id`. An invoice requires at
    /// least one, though nothing here is ever routed over.
    // TODO(nicole): make this more comprehensive
    fn payment_path(node_pk: PublicKey, id: u32) -> BlindedPaymentPath {
        BlindedPaymentPath::from_blinded_path_and_payinfo(
            node_pk,
            node_pk,
            vec![BlindedHop {
                blinded_node_id: node_pk,
                encrypted_payload: id.to_be_bytes().to_vec(),
            }],
            BlindedPayInfo {
                fee_base_msat: 0,
                fee_proportional_millionths: 0,
                cltv_expiry_delta: 0,
                htlc_minimum_msat: 0,
                htlc_maximum_msat: u64::MAX,
                features: BlindedHopFeatures::empty(),
            },
        )
    }
}

#[cfg(test)]
mod test {
    use base64::Engine;
    use lexe_common::test_utils::{arbitrary, roundtrip};
    use lexe_crypto::rng::FastRng;
    use proptest::{arbitrary::any, prop_assert_eq, proptest};

    use super::*;

    #[test]
    fn invoice_serde_roundtrip() {
        roundtrip::fromstr_json_string_equiv::<Bolt12Invoice>();
    }

    #[test]
    fn invoice_deserializes_base64() {
        proptest!(|(invoice in any::<Bolt12Invoice>())| {
            let base64 = base64::engine::general_purpose::STANDARD
                .encode(invoice.to_bytes());
            let json = serde_json::to_string(&base64).unwrap();
            let invoice2 = serde_json::from_str::<Bolt12Invoice>(&json).unwrap();
            prop_assert_eq!(invoice, invoice2);
        });
    }

    /// Invoices persisted in the legacy base64 format still deserialize.
    /// Snapshot sourced from [`dump_invoice_snapshot`].
    #[test]
    fn invoice_snapshot() {
        let base64 = "\"ADBfp54WGN5dMIQcFYJv69yF1GF2QYWsZ8cxzBSp3xXKl/J6/Etr5dEzLDaW73zF\
            icwEMFwtpeJZALTl8c7KHW+3NLKhqwnvpD5katRRYG7Tn6WoHE+0TDHAxfCqYdZN\
            0GxmKQrQ84a7kwvnsb0LPA3vu79xG2IvGw3xsLemP/Crk6El8KeKmcK/wqDzs6mn\
            OifyjoCpXCfkiqZgcPCcgp578puit/OBv4t0eSRLaTLxjJe5w4nxs5Sq8YSHki4/\
            wpbCjy7zvI2+XHfIuu+7vyUNcUU8wphECSIuwqXigK7xtIe7XMKl87iKh3Hxn7Wm\
            KyRfwqXzupOKf/C7hbAq8o2BhPC5k4xffy448Lihpe+/vXAm8JSul/GfpbUA8LO8\
            vQ0xP0Txr72uOn8iXE0uJDzzjKmOMA4ILX8dI3CW9pcWIQJt6knJIK8pqjs6NAPb\
            kuka19bNOGfVwKHogVVYHKTXZFIIHKjcoS1h1tRYIQJgi2RkM/XSzY6AqFTNTr5H\
            XB8P5KHy1YUhdQ0qWxDrf6BqAm3qSckgrymqOzo0A9uS6RrX1s04Z9XAoeiBVVgc\
            pNdkAm3qSckgrymqOzo0A9uS6RrX1s04Z9XAoeiBVVgcpNdkAQJt6knJIK8pqjs6\
            NAPbkuka19bNOGfVwKHogVVYHKTXZAAEAAAAAKIcAAAAAAAAAAAAAAAAAAAAAAAA\
            //////////8AAKQI/kYQapMn5M6oILA3GDsg5s1K9TcAbUXcQp2weV5jwZvQ8k0C\
            R75hYcmQqggcqNyhLWHW1LAhAm3qSckgrymqOzo0A9uS6RrX1s04Z9XAoeiBVVgc\
            pNdk8EAJbDdNPqObu1lL4F1owcsqaiCL6WO95FWtTlHbzBQzjg8P65pzW4MrULBy\
            jFNmVN3lgzPv2YRMPgu7anYRKlqp\"";
        let bech32 = "\"lni1qqc9lfu7zcvduhfssswptqn0a0wgt4rpweqcttr8cucuc99fmu2u49lj0t7y\
            k6l96yejcd5kaa7vtzwvqsc9ctd9ufvspd89788v58t0ku6t9gdtp8h6g0nydt29\
            zcrw6w06t2quf76ycvwqchc25cwkfhgxce3fptg08p4mjv970vdapv7qmmamhac3\
            kc30rvxlrv9h5cllp2un5yjlpfu2n8ptls4q7we6nfe6ylegaq9ftsn7fz4xvpc0\
            p8yzneal9xazklecr0utw3ujgjmfxtcce9aecwylrvu54tccfpuj9clu99kz3uh0\
            80ydhew80j96a7am7fgdw9znes5cgsyjytkz5h3gpth3kjrmkhxz5hem3z58w8ce\
            lddx9vj9ls497waf8znl7zactvp272xcrp8shxfcchml9cu0pw9p5hhml0tsymcf\
            ft5h7x06tdgq7zeme0gdxyl5fud0hkhr5lezt3xjufpu7wx2nr3spcyz6lcaydcf\
            da5hzcssym02f8yjptef4gan5dqrmwfwjxkh6mxnse74czs73q24tqw2f4my2gyp\
            e2xu5ykkr4k5tqssycytv3jr8awjek8gp2z5e48tu36uru87fg0j6kzjzagd9fd3\
            p6ml5p4qym02f8yjptef4gan5dqrmwfwjxkh6mxnse74czs73q24tqw2f4myqfk7\
            5jwfyzhjn23m8g6q8kujaydd04kd8pnats9pazq42kqu5ntkgqgzdh4ynjfq4u56\
            5we6xspahyhfrttadnfcvl2upg0gs924s89y6ajqqpqqqqqqpgsuqqqqqqqqqqqq\
            qqqqqqqqqqqqqqqqplllllllllllluqqpfqglerpq65nyljva2pqkqm3swequmx5\
            4afhqpk5thzznkc8jhnrcxdapujdqfrmuctpexg25zqu4rw2zttp6m2tqggzdh4y\
            njfq4u565we6xspahyhfrttadnfcvl2upg0gs924s89y6aj0qsqfdsm5604rnwa4\
            jjlqt45vrje2dgsgh6trhhj9tt2w28duc9pn3c8sl6u6wddcx26skpegc5mx2nw7\
            tqenalvcgnp7pwak5as39fd2j\"";

        let from_base64 =
            serde_json::from_str::<Bolt12Invoice>(base64).unwrap();
        let from_bech32 =
            serde_json::from_str::<Bolt12Invoice>(bech32).unwrap();
        assert_eq!(from_base64, from_bech32);
        assert_eq!(serde_json::to_string(&from_bech32).unwrap(), bech32);
    }

    /// Prints one invoice in both formats, for [`invoice_snapshot`].
    ///
    /// ```bash
    /// $ cargo test -p lexe-api-core --lib -- bolt12_invoice::test::dump_invoice_snapshot --ignored --show-output
    /// ```
    #[ignore]
    #[test]
    fn dump_invoice_snapshot() {
        /// The serializer before bech32.
        #[derive(Serialize)]
        struct Legacy(#[serde(with = "lexe_serde::base64_or_bytes")] Vec<u8>);

        let mut rng = FastRng::from_u64(22);
        let invoice = arbitrary::gen_value(&mut rng, any::<Bolt12Invoice>());
        let legacy =
            serde_json::to_string(&Legacy(invoice.to_bytes())).unwrap();
        println!("base64: {legacy}");
        println!("bech32: {}", serde_json::to_string(&invoice).unwrap());
    }
}
