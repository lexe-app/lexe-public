//! Form field validators.

use lexe_common::ln::network::Network as NetworkRs;
use lexe_crypto::password;
use lexe_payment_uri::{LexePayUrl, LexeUri, PaymentUri};
use secrecy::Zeroize;

use crate::ffi::types::Network;

/// Validate whether `password` has an appropriate length.
///
/// The return type is a bit funky: `Option<String>`. `None` means
/// `address_str` is valid, while `Some(msg)` means it is not (with given
/// error message). We return in this format to better match the flutter
/// `FormField` validator API.
///
/// flutter_rust_bridge:sync
pub fn validate_password(mut password: String) -> Option<String> {
    let result = password::validate_password_len(&password);
    password.zeroize();
    match result {
        Ok(()) => None,
        Err(err) => Some(err.to_string()),
    }
}

/// flutter_rust_bridge:sync
pub fn suggest_mnemonic_words(prefix: &str, take: usize) -> Vec<String> {
    bip39::Language::English
        .words_by_prefix(prefix)
        .iter()
        .take(take)
        .copied()
        .map(|w| w.to_owned())
        .collect()
}

/// flutter_rust_bridge:sync
pub fn is_mnemonic_word(word: &str) -> bool {
    bip39::Language::English.find_word(word).is_some()
}

/// Parse a raw mnemonic phrase from clipboard text.
///
/// Returns `Ok(Vec<String>)` with exactly 24 valid BIP-39 words,
/// or an error with a user-friendly message.
///
/// flutter_rust_bridge:sync
pub fn parse_mnemonic_phrase(raw: String) -> anyhow::Result<Vec<String>> {
    let lang = bip39::Language::English;
    let is_number = |t: &str| t.trim_end_matches('.').parse::<u32>().is_ok();

    // Preprocess: filter out numbered prefixes, normalize to lowercase.
    let words = raw
        .split_whitespace()
        .filter(|t| !is_number(t))
        .map(|t| t.trim_end_matches('.').to_lowercase())
        .collect::<Vec<_>>();

    anyhow::ensure!(
        words.len() == 24,
        "seed phrase must have exactly 24 words"
    );

    // Validate words and checksum.
    let _ = bip39::Mnemonic::parse_in_normalized(lang, &words.join(" "))
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    Ok(words)
}

/// Parse an on-chain address from a bare address, a `bitcoin:` URI, or a Lexe
/// link wrapping either. Returns the first one valid for `network`, if any.
///
/// flutter_rust_bridge:sync
pub fn parse_onchain_address(network: Network, text: &str) -> Option<String> {
    let payment_uri = match PaymentUri::parse(text).ok()? {
        PaymentUri::LexePayUrl(LexePayUrl { payment_uri })
        | PaymentUri::LexeUri(LexeUri { payment_uri }) => *payment_uri,
        payment_uri => payment_uri,
    };
    let addresses = match payment_uri {
        PaymentUri::Address(address) => vec![address],
        PaymentUri::Bip321Uri(uri) => uri.onchain,
        _ => return None,
    };

    let network = NetworkRs::from(network).to_bitcoin();
    addresses
        .into_iter()
        .find_map(|address| address.require_network(network).ok())
        .map(|address| address.to_string())
}

#[cfg(test)]
mod test {
    use super::*;

    // A valid 24-word BIP-39 mnemonic for testing.
    const VALID_WORDS: [&str; 24] = [
        "abandon", "abandon", "abandon", "abandon", "abandon", "abandon",
        "abandon", "abandon", "abandon", "abandon", "abandon", "abandon",
        "abandon", "abandon", "abandon", "abandon", "abandon", "abandon",
        "abandon", "abandon", "abandon", "abandon", "abandon", "art",
    ];

    #[test]
    fn parse_space_separated() {
        let input = VALID_WORDS.join(" ");
        assert_eq!(parse_mnemonic_phrase(input).unwrap(), VALID_WORDS);
    }

    #[test]
    fn parse_various_whitespace() {
        // Tabs, newlines, extra spaces, uppercase - all normalized.
        let input = format!(
            "  ABANDON\t{}\n{}  ",
            VALID_WORDS[1..12].join("\t"),
            VALID_WORDS[12..24].join("\n"),
        );
        assert_eq!(parse_mnemonic_phrase(input).unwrap(), VALID_WORDS);
    }

    #[test]
    fn parse_numbered_format() {
        // Legacy format: "1. word1 2. word2 ..."
        let input = VALID_WORDS
            .iter()
            .enumerate()
            .map(|(i, w)| format!("{}. {}", i + 1, w))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(parse_mnemonic_phrase(input).unwrap(), VALID_WORDS);
    }

    #[test]
    fn error_invalid_input() {
        // Wrong word count.
        let err =
            parse_mnemonic_phrase(VALID_WORDS[0..5].join(" ")).unwrap_err();
        assert!(err.to_string().contains("24 words"));

        // Valid 12-word mnemonic rejected (we require exactly 24).
        let twelve = "abandon abandon abandon abandon abandon abandon \
                      abandon abandon abandon abandon abandon about";
        let err = parse_mnemonic_phrase(twelve.to_owned()).unwrap_err();
        assert!(err.to_string().contains("24 words"));

        // Invalid word.
        let mut words = VALID_WORDS.to_vec();
        words[5] = "notaword";
        let err = parse_mnemonic_phrase(words.join(" ")).unwrap_err();
        assert!(err.to_string().contains("unknown word"));
    }

    #[test]
    fn parse_onchain_address_from_uri() {
        const ADDR: &str = "bc1qxy2kgdygjrsqtzq2n0yrf2493p83kkfjhx0wlh";
        const TESTNET_ADDR: &str = "tb1qw508d6qejxtdg4y5r3zarvary0c5xw7kxpjzsx";
        let parse = |text: &str| parse_onchain_address(Network::Mainnet, text);
        let addr = Some(ADDR.to_owned());

        assert_eq!(parse(ADDR), addr);
        assert_eq!(parse(&format!("bitcoin:{ADDR}?amount=0.1")), addr);
        assert_eq!(parse(&format!("bitcoin:?bc={ADDR}")), addr);
        assert_eq!(
            parse(&format!("bitcoin:?tb={TESTNET_ADDR}&bc={ADDR}")),
            addr
        );
        assert_eq!(parse(&format!("lexe:bitcoin:{ADDR}")), addr);

        assert_eq!(parse(""), None);
        assert_eq!(parse("bitcoin:satoshi@lexe.app"), None);
        assert_eq!(parse(TESTNET_ADDR), None);
    }
}
