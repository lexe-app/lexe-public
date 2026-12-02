//! SGX provides a number of ISA extensions which can be called in-enclave.
//! This module provides APIs for these. Outside of SGX, dummy data is
//! returned. See [`sgx_isa`] for more info.

use std::{borrow::Cow, sync::LazyLock};

use cfg_if::cfg_if;
#[cfg(not(target_env = "sgx"))]
use lexe_byte_array::ByteArray;
#[cfg(target_env = "sgx")]
use lexe_std::array::{self, ArrayExt};
use ring::{
    aead::{
        AES_256_GCM, Aad, BoundKey, Nonce, NonceSequence, OpeningKey,
        SealingKey, UnboundKey,
    },
    hkdf::{self, HKDF_SHA256},
};
use sgx_isa::{Keyname, Keypolicy};

use crate::{
    platform as enclave,
    types::{
        Error, MachineId, Measurement, MinCpusvn, Sealed, attributes,
        miscselect, xfrm,
    },
};

// TODO(phlip9): if `ring` ever supports zeroizing, take a pass at zeroizing
// all secrets in here.

// --- SGX 'Platform APIs' --- //
// These call ISA extensions provided by SGX, or return dummy data if non-SGX.

/// Get an [`sgx_isa::Report`] for the current enclave by calling [`EREPORT`].
///
/// [`EREPORT`]: https://phlip9.com/notes/confidential%20computing/intel%20SGX/SGX%20lingo/#report-ereport
pub fn report() -> &'static sgx_isa::Report {
    static SELF_REPORT: LazyLock<sgx_isa::Report> = LazyLock::new(|| {
        cfg_if! {
            if #[cfg(target_env = "sgx")] {
                sgx_isa::Report::for_self()
            } else {
                sgx_isa::Report {
                    cpusvn: MinCpusvn::CURRENT.to_array(),
                    miscselect: miscselect::LEXE_FLAGS,
                    _reserved1: [0; 28],
                    attributes: sgx_isa::Attributes {
                        // Just use prod value since the flags are fake anyway
                        flags: attributes::LEXE_FLAGS_PROD,
                        xfrm: xfrm::LEXE_FLAGS,
                    },
                    mrenclave: enclave::measurement().to_array(),
                    _reserved2: [0; 32],
                    mrsigner: enclave::signer().to_array(),
                    _reserved3: [0; 96],
                    isvprodid: 0u16,
                    isvsvn: 0u16,
                    _reserved4: [0; 60],
                    // This is newtyped in `lexe_tls_attest_server::quote`
                    reportdata: [0; 64],
                    keyid: MACHINE_ID_KEY_ID,
                    mac: [0; 16],
                }
            }
        }
    });

    &SELF_REPORT
}

/// Return the current enclave measurement.
///
/// + In SGX, this is often called the [`MRENCLAVE`].
/// + In mock mode, this returns a fixed value.
/// + The enclave measurement is a SHA-256 hash summary of the enclave code and
///   initial memory contents.
/// + This hash uniquely identifies an enclave; any change to the code will also
///   change the measurement.
///
/// [`MRENCLAVE`]: https://phlip9.com/notes/confidential%20computing/intel%20SGX/SGX%20lingo/#enclave-measurement-mrenclave
pub fn measurement() -> Measurement {
    cfg_if! {
        if #[cfg(target_env = "sgx")] {
            Measurement::new(enclave::report().mrenclave)
        } else {
            crate::dev::measurement()
                .unwrap_or(Measurement::MOCK_ENCLAVE)
        }
    }
}

/// Retrieve the enclave signer measurement of the current running enclave.
/// Every enclave is signed with an RSA keypair, plus some extra metadata.
///
/// + In SGX, this value is called the [`MRSIGNER`].
/// + In mock mode, this returns a fixed value.
/// + The signer is a 3072-bit RSA keypair with exponent=3. The signer
///   measurement is the SHA-256 hash of the (little-endian) public key modulus.
///
/// [`MRSIGNER`]: https://phlip9.com/notes/confidential%20computing/intel%20SGX/SGX%20lingo/#signer-measurement-mrsigner
pub fn signer() -> Measurement {
    cfg_if! {
        if #[cfg(target_env = "sgx")] {
            Measurement::new(enclave::report().mrsigner)
        } else {
            Measurement::MOCK_SIGNER
        }
    }
}

/// Get the current machine id from inside an enclave.
pub fn machine_id() -> MachineId {
    cfg_if! {
        if #[cfg(target_env = "sgx")] {
            // This should never panic unless we run on very old SGX hardware.
            let bytes = helpers::machine_id_keyrequest()
                .egetkey()
                .expect("Failed to get machine id");

            MachineId::new(bytes)
        } else {
            MachineId::MOCK
        }
    }
}

/// Seal and encrypt data in an enclave so that it's only readable inside
/// another enclave running the same software.
///
/// Users should also provide a unique domain-separation `label` for each
/// unique sealing type or location.
///
/// Data is currently encrypted with AES-256-GCM using the [`ring`] backend.
///
/// In SGX, this sealed data is only readable by other enclave instances
/// with the exact same [`MRENCLAVE`] measurement. The sealing key also
/// commits to the platform [CPUSVN], meaning enclaves running on platforms
/// with out-of-date SGX TCB will be unable to unseal data sealed on updated
/// SGX platforms.
///
/// SGX sealing keys are sampled uniquely and only used to encrypt data
/// once. In effect, `random_key_id` is a nonce whose key is only derivable
/// inside an enclave with an exactly matching [`MRENCLAVE`] (among other
/// things).
///
/// [`MRENCLAVE`]: https://phlip9.com/notes/confidential%20computing/intel%20SGX/SGX%20lingo/#enclave-measurement-mrenclave
/// [CPUSVN]: https://phlip9.com/notes/confidential%20computing/intel%20SGX/SGX%20lingo/#security-version-number-svn
pub fn seal(
    random_key_id: [u8; 32],
    label: &[u8],
    data: Cow<'_, [u8]>,
) -> Result<Sealed<'static>, Error> {
    let mut sealing_key = helpers::derive_sealing_key(random_key_id, label)?;

    let mut ciphertext = data.into_owned();
    sealing_key
        .seal_in_place_append_tag(Aad::empty(), &mut ciphertext)
        .map_err(|_| Error::SealInputTooLarge)?;

    Ok(Sealed {
        key_id: random_key_id,
        ciphertext: Cow::Owned(ciphertext),
    })
}

/// Unseal and decrypt data previously sealed with [`seal`].
pub fn unseal(sealed: Sealed<'_>, label: &[u8]) -> Result<Vec<u8>, Error> {
    if sealed.ciphertext.len() < Sealed::TAG_LEN {
        return Err(Error::UnsealInputTooSmall);
    }

    let mut unsealing_key =
        helpers::derive_unsealing_key(sealed.key_id, label)?;

    let mut ciphertext = sealed.ciphertext.into_owned();
    let plaintext_len = unsealing_key
        .open_in_place(Aad::empty(), &mut ciphertext)
        .map_err(|_| Error::UnsealDecryptionError)?
        .len();

    // Unsealing happens in-place; truncate to the decrypted plaintext.
    ciphertext.truncate(plaintext_len);
    Ok(ciphertext)
}

/// Fixed key ID used for machine ID derivation.
const MACHINE_ID_KEY_ID: [u8; 32] = *b"~~~~ LEXE MACHINE ID KEY ID ~~~~";

mod helpers {
    use super::*;

    #[cfg_attr(not(target_env = "sgx"), allow(dead_code))]
    pub(super) fn machine_id_keyrequest() -> sgx_isa::Keyrequest {
        // Bind the signer (Lexe) rather than the enclave so all our enclaves
        // derive the same machine id.
        let keypolicy = Keypolicy::MRSIGNER;

        // SGX still binds INIT and DEBUG when the attribute mask is zero.
        let attribute_mask: u64 = 0;
        let xfrm_mask: u64 = 0;
        let misc_mask: u32 = 0;

        // Not a secret value. No reason to ever bump this.
        let isvsvn = 0;

        // Prevent very old platforms from getting the identifier. This is not a
        // security mitigation, just an early signal that a platform wasn't
        // brought up correctly.
        let cpusvn = MinCpusvn::CURRENT;

        sgx_isa::Keyrequest {
            keyname: Keyname::Seal as _,
            keypolicy,
            isvsvn,
            cpusvn: cpusvn.to_array(),
            attributemask: [attribute_mask, xfrm_mask],
            miscmask: misc_mask,
            keyid: MACHINE_ID_KEY_ID,
            ..Default::default()
        }
    }

    /// Build the SGX [`sgx_isa::Keyrequest`] for a unique, encrypt-at-most-once
    /// sealing key bound to this enclave's `MRENCLAVE` and sealing policy.
    #[cfg_attr(not(target_env = "sgx"), allow(dead_code))]
    pub(super) fn sealing_keyrequest(key_id: [u8; 32]) -> sgx_isa::Keyrequest {
        let attribute_mask: u64 = attributes::LEXE_MASK.bits();
        let xfrm_mask: u64 = xfrm::LEXE_MASK;
        let misc_mask: u32 = miscselect::LEXE_MASK.bits();

        // Since we only ever use the `MRENCLAVE` key policy, the ISVSVN doesn't
        // provide us any value. If there was a vulnerability discovered in the
        // node enclave, we would need to cut a new release, which has a
        // different MRENCLAVE anyway and therefore the old version can't unseal
        // the new data.
        let isvsvn = 0;

        // Commit to a _fixed_ CPUSVN checkpoint to reduce operational
        // complexity. When we need to bump the CPUSVN committed version (either
        // periodically or in response to a vulnerability disclosure), we'll cut
        // a new release (i.e., different MRENCLAVE) with the updated CPUSVN.
        let cpusvn = MinCpusvn::CURRENT;

        sgx_isa::Keyrequest {
            keyname: Keyname::Seal as _,
            keypolicy: Keypolicy::MRENCLAVE,
            isvsvn,
            cpusvn: cpusvn.to_array(),
            attributemask: [attribute_mask, xfrm_mask],
            miscmask: misc_mask,
            keyid: key_id,
            ..Default::default()
        }
    }

    // TODO(phlip9): will need wrapper types around SealingKey and OpeningKey to
    // successfully implement Zeroize...

    pub(super) fn derive_sealing_key(
        key_id: [u8; 32],
        label: &[u8],
    ) -> Result<SealingKey<OnlyOnce>, Error> {
        Ok(SealingKey::new(
            derive_unbound_key(key_id, label)?,
            single_use_nonce(key_id),
        ))
    }

    pub(super) fn derive_unsealing_key(
        key_id: [u8; 32],
        label: &[u8],
    ) -> Result<OpeningKey<OnlyOnce>, Error> {
        Ok(OpeningKey::new(
            derive_unbound_key(key_id, label)?,
            single_use_nonce(key_id),
        ))
    }

    fn derive_unbound_key(
        key_id: [u8; 32],
        label: &[u8],
    ) -> Result<UnboundKey, Error> {
        cfg_if! {
            if #[cfg(target_env = "sgx")] {
                /// We salt the HKDF for domain separation purposes.
                const HKDF_SALT: [u8; 32] =
                    array::pad(*b"LEXE-REALM::SgxSealing");
                let key_material = sealing_keyrequest(key_id).egetkey()?;
                Ok(UnboundKey::from(
                    hkdf::Salt::new(HKDF_SHA256, &HKDF_SALT)
                        .extract(key_material.as_slice())
                        .expand(&[label], &AES_256_GCM)
                        .expect(
                            "Failed to derive sealing key from key material",
                        ),
                ))
            } else {
                // Mock sealing: derives a key directly from the public `key_id`
                // and provides no security whatsoever.
                Ok(UnboundKey::from(
                    hkdf::Salt::new(HKDF_SHA256, &[0x42; 32])
                        .extract(key_id.as_slice())
                        .expand(&[label], &AES_256_GCM)
                        .expect(
                            "Failed to derive sealing key from key material",
                        ),
                ))
            }
        }
    }

    /// We sample a unique sealing key per seal request; in SGX, grab the
    /// trailing random bytes of `key_id` as the nonce.
    fn single_use_nonce(key_id: [u8; 32]) -> OnlyOnce {
        cfg_if! {
            if #[cfg(target_env = "sgx")] {
                let (_, nonce) = key_id.rsplit_array_ref_stable::<12>();
                OnlyOnce::new(Nonce::assume_unique_for_key(*nonce))
            } else {
                let _ = key_id;
                OnlyOnce::new(Nonce::assume_unique_for_key([0u8; 12]))
            }
        }
    }

    /// A nonce wrapper that panics if a `Nonce` is seal/unseal'ed more than
    /// once.
    pub(super) struct OnlyOnce(Option<Nonce>);

    impl OnlyOnce {
        fn new(nonce: Nonce) -> Self {
            Self(Some(nonce))
        }
    }

    impl NonceSequence for OnlyOnce {
        fn advance(&mut self) -> Result<Nonce, ring::error::Unspecified> {
            Ok(self
                .0
                .take()
                .expect("sealed / unseal more than once with the same key"))
        }
    }
}

#[cfg(test)]
mod test {
    use proptest::{arbitrary::any, prop_assume, proptest, strategy::Strategy};
    use ring::aead::AES_256_GCM;

    use super::*;

    #[test]
    fn test_measurement_consistent() {
        let m1 = enclave::measurement();
        let m2 = enclave::measurement();
        assert_eq!(m1, m2);
    }

    #[test]
    fn test_machine_id_consistent() {
        let m1 = enclave::machine_id();
        let m2 = enclave::machine_id();
        assert_eq!(m1, m2);
    }

    #[test]
    fn test_sealing_roundtrip_basic() {
        let random_key_id = [0x69; 32];
        let sealed =
            enclave::seal(random_key_id, b"", b"".as_slice().into()).unwrap();
        let unsealed = enclave::unseal(sealed, b"").unwrap();
        assert_eq!(&unsealed, b"");

        let sealed = enclave::seal(
            random_key_id,
            b"cool label",
            b"cool data".as_slice().into(),
        )
        .unwrap();
        let unsealed = enclave::unseal(sealed, b"cool label").unwrap();
        assert_eq!(&unsealed, b"cool data");
    }

    #[test]
    fn test_sealing_keyrequest_policy() {
        let key_id = [0x69; 32];
        let req = helpers::sealing_keyrequest(key_id);
        assert_eq!(req.keyname, Keyname::Seal as u16);
        assert_eq!(req.keypolicy, Keypolicy::MRENCLAVE);
        assert_eq!(req.isvsvn, 0);
        assert_eq!(req.cpusvn, MinCpusvn::CURRENT.to_array());
        assert_eq!(
            req.attributemask,
            [attributes::LEXE_MASK.bits(), xfrm::LEXE_MASK],
        );
        assert_eq!(req.miscmask, miscselect::LEXE_MASK.bits());
        assert_eq!(req.keyid, key_id);

        // Even with MACHINE_ID_KEY_ID, sealing stays in the MRENCLAVE domain
        // and cannot produce the signer-bound machine ID request.
        let machine_req = helpers::machine_id_keyrequest();
        let seal_machine_req = helpers::sealing_keyrequest(MACHINE_ID_KEY_ID);
        assert_eq!(machine_req.keypolicy, Keypolicy::MRSIGNER);
        assert_eq!(seal_machine_req.keypolicy, Keypolicy::MRENCLAVE);
        assert_ne!(seal_machine_req, machine_req);
    }

    #[test]
    fn test_unseal_rejects_short_ciphertext() {
        for len in 0..Sealed::TAG_LEN {
            let sealed = Sealed {
                key_id: [0x69; 32],
                ciphertext: vec![0u8; len].into(),
            };
            assert!(matches!(
                enclave::unseal(sealed, b"label"),
                Err(Error::UnsealInputTooSmall),
            ));
        }
    }

    #[test]
    fn test_sealing_roundtrip_proptest() {
        let arb_label = any::<Vec<u8>>();
        let arb_data = any::<Vec<u8>>();

        proptest!(|(
            random_key_id in any::<[u8; 32]>(),
            label in arb_label,
            data in arb_data,
        )| {
            let sealed = enclave::seal(random_key_id, &label, data.clone().into()).unwrap();
            let unsealed = enclave::unseal(sealed, &label).unwrap();
            assert_eq!(&data, &unsealed);
        });
    }

    #[test]
    fn test_sealing_detects_ciphertext_change() {
        let arb_label = any::<Vec<u8>>();
        let arb_data = any::<Vec<u8>>();
        let arb_mutation = any::<Vec<u8>>()
            .prop_filter("can't be empty or all zeroes", |m| {
                !m.is_empty() && !m.iter().all(|x| x == &0u8)
            });

        proptest!(|(
            random_key_id in any::<[u8; 32]>(),
            label in arb_label,
            data in arb_data,
            mutation in arb_mutation,
        )| {
            let sealed = enclave::seal(random_key_id, &label, data.into()).unwrap();

            let key_id = sealed.key_id;
            let ciphertext_original = sealed.ciphertext.into_owned();
            let mut ciphertext = ciphertext_original.clone();

            for (c, m) in ciphertext.iter_mut().zip(mutation.iter()) {
                *c ^= m;
            }

            prop_assume!(ciphertext != ciphertext_original);

            let sealed = Sealed {
                key_id,
                ciphertext: ciphertext.into(),
            };

            assert!(matches!(
                enclave::unseal(sealed, &label),
                Err(Error::UnsealDecryptionError),
            ));
        });
    }

    #[test]
    fn test_sealing_detects_key_id_change() {
        let mut sealed = enclave::seal(
            [0x69; 32],
            b"cool label",
            b"cool data".as_slice().into(),
        )
        .unwrap();
        sealed.key_id[0] ^= 1;

        assert!(matches!(
            enclave::unseal(sealed, b"cool label"),
            Err(Error::UnsealDecryptionError),
        ));
    }

    #[test]
    fn test_constants() {
        assert_eq!(AES_256_GCM.tag_len(), Sealed::TAG_LEN);
    }
}
