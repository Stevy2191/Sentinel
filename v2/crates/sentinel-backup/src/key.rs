//! The backup key: 32 random bytes that open every backup of an install.
//!
//! It is written for people, since somebody has to keep it away from the
//! server: 56 letters and digits in groups of four, without the ones that
//! look alike (no I, L, O or U), and with a checksum that catches typos.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::BackupError;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECK: usize = 3;
const BYTES: usize = 32 + CHECK;
const LETTERS: usize = BYTES * 8 / 5;

/// The key. Wiped from memory when dropped; never printed by `Debug`.
#[derive(Clone)]
pub struct BackupKey(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BackupKey(id {}, redacted)", self.id())
    }
}

fn checksum(key: &[u8]) -> [u8; CHECK] {
    let digest = Sha256::new_with_prefix(b"sentinel backup key check\0")
        .chain_update(key)
        .finalize();
    [digest[0], digest[1], digest[2]]
}

impl BackupKey {
    /// A new random key.
    pub fn generate() -> Result<Self, BackupError> {
        let mut k = Zeroizing::new([0_u8; 32]);
        getrandom::fill(k.as_mut()).map_err(|e| BackupError::Random(e.to_string()))?;
        Ok(Self(k))
    }

    /// The key itself.
    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Reads what [`BackupKey::to_text`] wrote. Case, spaces and dashes do
    /// not matter, and O, I and L are read as the digits they look like.
    pub fn parse(text: &str) -> Result<Self, BackupError> {
        let mut out = Zeroizing::new([0_u8; BYTES]);
        let (mut bits, mut held, mut at, mut letters) = (0_u32, 0_u32, 0_usize, 0_usize);
        for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let value = ALPHABET
                .iter()
                .position(|a| char::from(*a) == c)
                .and_then(|p| u32::try_from(p).ok())
                .ok_or(BackupError::BadKey)?;
            letters += 1;
            if letters > LETTERS {
                return Err(BackupError::BadKey);
            }
            held = (held << 5) | value;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                out[at] = u8::try_from((held >> bits) & 0xff).unwrap_or_default();
                held &= (1 << bits) - 1;
                at += 1;
            }
        }
        if letters != LETTERS || checksum(&out[..32]) != out[32..] {
            return Err(BackupError::BadKey);
        }
        let mut k = Zeroizing::new([0_u8; 32]);
        k.copy_from_slice(&out[..32]);
        Ok(Self(k))
    }

    /// The key as people keep it: `ABCD-EFGH-...`, 14 groups of four.
    pub fn to_text(&self) -> Zeroizing<String> {
        let mut all = Zeroizing::new([0_u8; BYTES]);
        all[..32].copy_from_slice(self.0.as_ref());
        all[32..].copy_from_slice(&checksum(self.0.as_ref()));
        // Its final size, so that no copy is left behind by growing.
        let mut out = Zeroizing::new(String::with_capacity(LETTERS + LETTERS / 4));
        let (mut bits, mut held, mut n) = (0_u32, 0_u32, 0_usize);
        for b in all.iter() {
            held = (held << 8) | u32::from(*b);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                if n > 0 && n.is_multiple_of(4) {
                    out.push('-');
                }
                out.push(char::from(ALPHABET[((held >> bits) & 31) as usize]));
                held &= (1 << bits) - 1;
                n += 1;
            }
        }
        out
    }

    /// A short fingerprint, to tell which key a backup needs. It says nothing
    /// about the key.
    pub fn id(&self) -> String {
        let digest = Sha256::new_with_prefix(b"sentinel backup key id\0")
            .chain_update(self.0.as_ref())
            .finalize();
        digest[..4].iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() -> anyhow::Result<()> {
        for _ in 0..50 {
            let key = BackupKey::generate()?;
            let text = key.to_text();
            assert_eq!(text.len(), 14 * 4 + 13, "{}", text.len());
            assert_eq!(BackupKey::parse(&text)?.id(), key.id());
            let sloppy = format!(" {} \n", text.to_lowercase().replace('-', " "));
            assert_eq!(BackupKey::parse(&sloppy)?.bytes(), key.bytes());
            let alike = text.replace('0', "o").replace('1', "l");
            assert_eq!(BackupKey::parse(&alike)?.bytes(), key.bytes());
        }
        Ok(())
    }

    #[test]
    fn a_typo_is_noticed() -> anyhow::Result<()> {
        let text = BackupKey(Zeroizing::new([7; 32])).to_text().to_string();
        for (at, c) in text.char_indices().filter(|(_, c)| *c != '-') {
            let other = if c == 'Z' { 'Y' } else { 'Z' };
            let mut bad = text.clone();
            bad.replace_range(at..=at, &other.to_string());
            assert!(BackupKey::parse(&bad).is_err(), "{at}");
        }
        assert!(BackupKey::parse("").is_err());
        assert!(BackupKey::parse(&text[..text.len() - 1]).is_err());
        assert!(BackupKey::parse(&format!("{text}0")).is_err());
        Ok(())
    }

    #[test]
    fn debug_hides_it() {
        let key = BackupKey(Zeroizing::new([7; 32]));
        assert!(!format!("{key:?}").contains(&key.to_text()[..4]));
    }
}
