//! Whether a new version comes from Kuragari's maker: a minisign signature
//! that the maker's own computer adds to each release
//! (scripts/sign-release.sh). GitHub never has the key for it, so somebody who
//! takes over the account there can't make one.
//!
//! The signature also covers the file's name with the version in it, so an old
//! version can't be passed off as a new one.

use minisign_verify::{PublicKey, Signature, StreamVerifier};

/// The public halves of the keys that a release may be signed with, as
/// `minisign -G` prints them. More than one only while a new key takes over
/// (docs/RELEASING.md). scripts/install-linux.sh has them too, and
/// scripts/sign-release.sh reads them from here.
const KEYS: &[&str] = &["RWTijMg3+bV/VDkhXowMbkJelQDy18tV++0xOPeMGBBHbmpG9R1wnI+S"];

/// No signature is longer, even one of minisign's newer kind.
pub const MAX_SIZE: usize = 16 * 1024;

/// [`KEYS`], or a test server's in a debug build.
pub fn keys() -> Vec<String> {
    let test = if cfg!(debug_assertions) { std::env::var("KURAGARI_UPDATES_KEY").ok() } else { None };
    test.map_or_else(|| KEYS.iter().map(|k| k.to_string()).collect(), |k| vec![k])
}

/// A signature for the file `name` by one of our keys. Whether it fits what is
/// in the file, [`Self::check`] and its end say.
pub struct Signed {
    key: PublicKey,
    signature: Signature,
}

impl Signed {
    pub fn read(text: &str, name: &str, keys: &[String]) -> Option<Self> {
        let signature = Signature::decode(text).ok()?;
        if signature.trusted_comment() != name {
            return None;
        }
        // It begins only with the key that the signature names.
        let fits = |key: &PublicKey| key.verify_stream(&signature).is_ok();
        let key = keys.iter().filter_map(|k| PublicKey::from_base64(k).ok()).find(fits)?;
        Some(Signed { key, signature })
    }

    /// Takes the file in pieces. `None` never comes for what [`Self::read`] gave.
    pub fn check(&self) -> Option<StreamVerifier<'_>> {
        self.key.verify_stream(&self.signature).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_script_trusts_the_same_keys() {
        let script = include_str!("../../scripts/install-linux.sh");
        let keys = script.lines().find_map(|l| l.strip_prefix("keys=${KURAGARI_UPDATES_KEY:-\"")).expect("a line with the keys");
        let keys: Vec<&str> = keys.trim_end_matches("\"}").split_whitespace().collect();
        assert!(!KEYS.is_empty(), "without a key every update is refused: see docs/RELEASING.md");
        for key in KEYS {
            assert!(PublicKey::from_base64(key).is_ok(), "{key}");
            assert!(keys.contains(key), "{key}");
        }
    }
}
