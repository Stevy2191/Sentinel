//! Authenticator-app codes (TOTP, RFC 6238: HMAC-SHA1, 6 digits, 30-second
//! steps, as every authenticator app supports) and recovery codes.

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Seconds per code.
pub const STEP_SECONDS: u64 = 30;
/// Codes one step before or after now are accepted (clock drift).
pub const DRIFT_STEPS: u64 = 1;
/// Recovery codes issued at once.
pub const RECOVERY_CODES: usize = 10;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 base32 without padding, as authenticator apps expect.
pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        buffer = (buffer << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(BASE32[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(BASE32[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

/// A new 160-bit secret.
pub fn new_secret() -> Result<[u8; 20], getrandom::Error> {
    let mut s = [0u8; 20];
    getrandom::fill(&mut s)?;
    Ok(s)
}

/// The 6-digit code for a time step.
pub fn code_at(secret: &[u8], step: u64) -> u32 {
    // HMAC accepts keys of any length, so this cannot fail.
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(secret) else {
        return u32::MAX;
    };
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let value = (u32::from(digest[offset] & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    value % 1_000_000
}

/// The time step for a Unix time.
pub fn step_of(unix_seconds: u64) -> u64 {
    unix_seconds / STEP_SECONDS
}

/// The current Unix time.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Checks a typed code (spaces allowed) at `unix_seconds`. Returns the step
/// it matched, newest first, so the caller can refuse a step already used.
pub fn matching_step(secret: &[u8], typed: &str, unix_seconds: u64) -> Option<u64> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let wanted: u32 = digits.parse().ok()?;
    let now = step_of(unix_seconds);
    // Check every candidate (no early exit) so timing does not say which.
    let mut found = None;
    for step in (now.saturating_sub(DRIFT_STEPS)..=now + DRIFT_STEPS).rev() {
        if code_at(secret, step) == wanted && found.is_none() {
            found = Some(step);
        }
    }
    found
}

/// The `otpauth://` link an authenticator app reads from a QR code.
pub fn otpauth_uri(issuer: &str, account: &str, secret_b32: &str) -> String {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    format!(
        "otpauth://totp/{}:{}?secret={secret_b32}&issuer={}&algorithm=SHA1&digits=6&period=30",
        enc(issuer),
        enc(account),
        enc(issuer)
    )
}

/// New recovery codes (`xxxx-xxxx-xxxx-xxxx`, 80 random bits each) and
/// their hashes for storage.
pub fn new_recovery_codes() -> Result<(Vec<String>, Vec<[u8; 32]>), getrandom::Error> {
    let mut codes = Vec::with_capacity(RECOVERY_CODES);
    let mut hashes = Vec::with_capacity(RECOVERY_CODES);
    for _ in 0..RECOVERY_CODES {
        let mut raw = [0u8; 10];
        getrandom::fill(&mut raw)?;
        let plain = base32(&raw).to_lowercase();
        let shown = plain
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("-");
        hashes.push(recovery_hash(&shown));
        codes.push(shown);
    }
    Ok((codes, hashes))
}

/// The stored hash of a recovery code, ignoring case, spaces and dashes.
pub fn recovery_hash(typed: &str) -> [u8; 32] {
    let normal: String = typed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Sha256::digest(normal.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_6238_vectors() {
        // RFC 6238 appendix B, SHA-1, last 6 of the 8 digits.
        let secret = b"12345678901234567890";
        for (time, code) in [
            (59u64, 287_082u32),
            (1_111_111_109, 81_804),
            (1_111_111_111, 50_471),
            (1_234_567_890, 5_924),
            (2_000_000_000, 279_037),
        ] {
            assert_eq!(code_at(secret, step_of(time)), code, "t={time}");
        }
    }

    #[test]
    fn codes_match_within_one_step_only() {
        let secret = b"12345678901234567890";
        let t = 1_111_111_109;
        assert_eq!(matching_step(secret, "081804", t), Some(step_of(t)));
        assert_eq!(matching_step(secret, " 081 804 ", t), Some(step_of(t)));
        assert_eq!(matching_step(secret, "081804", t + 30), Some(step_of(t)));
        assert_eq!(matching_step(secret, "081804", t - 30), Some(step_of(t)));
        assert_eq!(matching_step(secret, "081804", t + 61), None);
        assert_eq!(matching_step(secret, "81804", t), None);
        assert_eq!(matching_step(secret, "08180a", t), None);
    }

    #[test]
    fn base32_and_otpauth() {
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "MY");
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(
            base32(b"12345678901234567890"),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
        let uri = otpauth_uri("Sentinel", "j.smith@example.org", "ABC");
        assert_eq!(
            uri,
            "otpauth://totp/Sentinel:j.smith%40example.org?secret=ABC&issuer=Sentinel&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn recovery_codes_are_random_and_forgiving_to_type() -> Result<(), getrandom::Error> {
        let (codes, hashes) = new_recovery_codes()?;
        assert_eq!(codes.len(), RECOVERY_CODES);
        assert_eq!(codes[0].len(), 19);
        assert_ne!(codes[0], codes[1]);
        assert_eq!(
            recovery_hash(&codes[0].to_uppercase().replace('-', " ")),
            hashes[0]
        );
        Ok(())
    }
}
