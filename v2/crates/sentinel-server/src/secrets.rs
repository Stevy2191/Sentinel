//! Encryption of secrets at rest (device logins, SMTP passwords, tokens for
//! integrations) with a key that never enters the database.
//!
//! The key is 32 random bytes. It comes from `SENTINEL_SECRET_KEY` if that
//! is set (base64), otherwise from `<secrets dir>/master.key`, which is
//! generated on the first start with mode 0600. A fingerprint of the key is
//! stored in the database ([`KeyRing::key_id`]) so a server started with the
//! wrong or a lost key refuses to start instead of failing to decrypt later.
//!
//! Values are sealed with AES-256-GCM. Each value is bound to a *context*
//! string (for example `setting:smtp.password` or `credential:42:password`)
//! as associated data, so a ciphertext copied into another row or field
//! does not decrypt.
//!
//! Nothing here logs or prints key material or plaintext: [`SecretKey`] and
//! [`KeyRing`] have redacting `Debug`, plaintext is returned as
//! [`SecretString`], and key bytes are wiped from memory on drop.
//! Developer notes: `v2/docs/dev/configuration.md`.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, Mac};
use secrecy::{ExposeSecret, SecretString};
use sentinel_backup::key::BackupKey;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// File name of the generated key inside the secrets directory.
pub const KEY_FILE: &str = "master.key";

/// First byte of every sealed value: the format version.
const FORMAT_V1: u8 = 1;
const KEY_ID_LEN: usize = 8;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 1 + KEY_ID_LEN + NONCE_LEN;

/// Errors from loading the key or sealing and opening values. Messages never
/// contain key material or plaintext.
#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    /// `SENTINEL_SECRET_KEY` or the key file is not 32 bytes of base64.
    #[error("{source_name} is not a valid key: it must be 32 random bytes in base64 (44 characters)")]
    BadKey {
        /// Where the key came from (env var name or file path).
        source_name: String,
    },
    /// `SENTINEL_BACKUP_KEY` or its file is not a backup key.
    #[error("{source_name} is not a backup key: it has 56 letters and digits, in 14 groups of four")]
    BadBackupKey {
        /// Where the key came from (env var name or file path).
        source_name: String,
    },
    /// The key file can be read by other users.
    #[error(
        "{path} can be read by other users (mode {mode:o}). Run: chmod 600 {path} \
         (and chmod 700 on its folder), then start Sentinel again"
    )]
    KeyFileTooOpen {
        /// The key file.
        path: String,
        /// Its permission bits.
        mode: u32,
    },
    /// Reading or creating the key file or folder failed.
    #[error("cannot {action} {path}: {source}")]
    Io {
        /// What we tried ("read", "create", ...).
        action: &'static str,
        /// The path involved.
        path: String,
        /// The OS error.
        source: std::io::Error,
    },
    /// The system random number generator failed.
    #[error("the system random number generator failed: {0}")]
    Random(String),
    /// A sealed value is damaged, was sealed for another context, or with
    /// another key.
    #[error("a stored secret could not be decrypted ({0})")]
    Open(&'static str),
}

/// The 32-byte master key. Wiped from memory when dropped.
pub struct SecretKey(Zeroizing<[u8; 32]>);

impl SecretKey {
    /// Generates a new random key.
    pub fn generate() -> Result<Self, SecretsError> {
        let mut k = Zeroizing::new([0u8; 32]);
        getrandom::fill(k.as_mut()).map_err(|e| SecretsError::Random(e.to_string()))?;
        Ok(Self(k))
    }

    /// Parses a base64 key; `source_name` names where it came from, for the
    /// error message.
    pub fn from_base64(text: &str, source_name: &str) -> Result<Self, SecretsError> {
        let bad = || SecretsError::BadKey {
            source_name: source_name.to_owned(),
        };
        let mut bytes = Zeroizing::new(B64.decode(text.trim()).map_err(|_| bad())?);
        if bytes.len() != 32 {
            return Err(bad());
        }
        let mut k = Zeroizing::new([0u8; 32]);
        k.copy_from_slice(&bytes);
        bytes.zeroize();
        Ok(Self(k))
    }

    /// The key as base64, for writing the key file. Handle with care.
    fn to_base64(&self) -> Zeroizing<String> {
        Zeroizing::new(B64.encode(self.0.as_slice()))
    }

    /// A short, non-reversible fingerprint of the key (16 hex characters).
    pub fn key_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(b"sentinel key id\0");
        h.update(self.0.as_slice());
        let digest = h.finalize();
        digest[..KEY_ID_LEN].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn key_id_bytes(&self) -> [u8; KEY_ID_LEN] {
        let mut h = Sha256::new();
        h.update(b"sentinel key id\0");
        h.update(self.0.as_slice());
        let digest = h.finalize();
        let mut out = [0u8; KEY_ID_LEN];
        out.copy_from_slice(&digest[..KEY_ID_LEN]);
        out
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretKey(id {}, redacted)", self.key_id())
    }
}

/// Where the key came from, for the startup log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    /// The `SENTINEL_SECRET_KEY` environment variable.
    Env,
    /// An existing key file.
    File(PathBuf),
    /// A key file generated on this start.
    Generated(PathBuf),
}

/// Loads the key: from `env_key` (the value of `SENTINEL_SECRET_KEY`) if
/// given, otherwise from the key file in `dir`, generating it if missing.
pub fn load_or_create_key(
    env_key: Option<&SecretString>,
    dir: &Path,
) -> Result<(SecretKey, KeySource), SecretsError> {
    if let Some(k) = env_key {
        return Ok((
            SecretKey::from_base64(k.expose_secret(), "SENTINEL_SECRET_KEY")?,
            KeySource::Env,
        ));
    }
    let path = dir.join(KEY_FILE);
    match read_key_file(&path) {
        Ok(key) => Ok((key, KeySource::File(path))),
        Err(SecretsError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {
            create_key_file(dir, &path)
        }
        Err(e) => Err(e),
    }
}

fn io_err(action: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> SecretsError {
    let path = path.display().to_string();
    move |source| SecretsError::Io { action, path, source }
}

fn read_key_file(path: &Path) -> Result<SecretKey, SecretsError> {
    SecretKey::from_base64(&read_private(path)?, &path.display().to_string())
}

/// A file only we can read.
fn read_private(path: &Path) -> Result<Zeroizing<String>, SecretsError> {
    let mut file = File::open(path).map_err(io_err("read", path))?;
    check_private(&file, path)?;
    let mut text = Zeroizing::new(String::new());
    file.read_to_string(&mut text).map_err(io_err("read", path))?;
    Ok(text)
}

#[cfg(unix)]
fn check_private(file: &File, path: &Path) -> Result<(), SecretsError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = file
        .metadata()
        .map_err(io_err("read", path))?
        .permissions()
        .mode()
        & 0o777;
    if mode & 0o077 != 0 {
        return Err(SecretsError::KeyFileTooOpen {
            path: path.display().to_string(),
            mode,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_file: &File, _path: &Path) -> Result<(), SecretsError> {
    Ok(())
}

/// File name of the backup key inside the secrets directory.
pub const BACKUP_KEY_FILE: &str = "backup.key";

/// Loads the key backups are encrypted with: from `env_key` (the value of
/// `SENTINEL_BACKUP_KEY`) if given, otherwise from the file in `dir`,
/// making it if missing.
pub fn load_or_create_backup_key(
    env_key: Option<&SecretString>,
    dir: &Path,
) -> Result<BackupKey, SecretsError> {
    let parse = |text: &str, source_name: String| {
        BackupKey::parse(text).map_err(|_| SecretsError::BadBackupKey { source_name })
    };
    if let Some(k) = env_key {
        return parse(k.expose_secret(), "SENTINEL_BACKUP_KEY".to_owned());
    }
    let path = dir.join(BACKUP_KEY_FILE);
    let read = || parse(&read_private(&path)?, path.display().to_string());
    match read() {
        Err(SecretsError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {
            let key = BackupKey::generate().map_err(|e| SecretsError::Random(e.to_string()))?;
            if create_private_file(dir, &path, &key.to_text())? {
                Ok(key)
            } else {
                read()
            }
        }
        other => other,
    }
}

/// Where a key waits that is not in use: `master.key.<id>`.
fn waiting(dir: &Path, file: &str, id: &str) -> PathBuf {
    dir.join(format!("{file}.{id}"))
}

/// Key files a restore laid beside the ones in use.
#[derive(Debug, Default)]
pub struct Ready(Vec<PathBuf>);

impl Ready {
    /// Removes them again: the restore failed.
    pub fn remove(self) {
        for path in self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Lays the keys of a backup beside the ones in use. Nothing changes until
/// [`adopt`] finds that the database wants them. A key that is in use already
/// is left out.
pub fn lay_ready(dir: &Path, secret: &SecretKey, backup: &BackupKey) -> Result<Ready, SecretsError> {
    let used = [
        read_key_file(&dir.join(KEY_FILE)).map(|k| k.key_id()).ok(),
        read_backup_key(&dir.join(BACKUP_KEY_FILE)).map(|k| k.id()).ok(),
    ];
    let mut ready = Ready::default();
    for (file, id, text) in [
        (KEY_FILE, secret.key_id(), secret.to_base64()),
        (BACKUP_KEY_FILE, backup.id(), backup.to_text()),
    ] {
        if used.iter().flatten().any(|u| *u == id) {
            continue;
        }
        let path = waiting(dir, file, &id);
        match create_private_file(dir, &path, &text) {
            Ok(true) => ready.0.push(path),
            Ok(false) => {}
            Err(e) => {
                ready.remove();
                return Err(e);
            }
        }
    }
    Ok(ready)
}

/// Makes the keys the database was used with the ones in use, if they lie
/// ready beside them: after a restore, and after going back from one. The
/// ones in use until now are kept the same way. `None` is a database without
/// a key yet.
pub fn adopt(dir: &Path, secret_id: Option<&str>, backup_id: Option<&str>) -> Result<bool, SecretsError> {
    let is_id = |id: &&str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric());
    let mut changed = false;
    if let Some(id) = secret_id.filter(is_id) {
        let current = |p: &Path| read_key_file(p).map(|k| (k.key_id(), k.to_base64()));
        changed |= adopt_one(dir, KEY_FILE, id, current)?;
    }
    if let Some(id) = backup_id.filter(is_id) {
        let current = |p: &Path| read_backup_key(p).map(|k| (k.id(), k.to_text()));
        changed |= adopt_one(dir, BACKUP_KEY_FILE, id, current)?;
    }
    Ok(changed)
}

fn adopt_one(
    dir: &Path,
    file: &str,
    wanted: &str,
    read: impl Fn(&Path) -> Result<(String, Zeroizing<String>), SecretsError>,
) -> Result<bool, SecretsError> {
    let (path, new) = (dir.join(file), waiting(dir, file, wanted));
    // It must be a whole key, and the right one.
    match read(&new) {
        Ok((id, _)) if id == wanted => {}
        _ => return Ok(false),
    }
    match read(&path) {
        Ok((id, _)) if id == wanted => return Ok(false),
        Ok((id, text)) => {
            create_private_file(dir, &waiting(dir, file, &id), &text)?;
        }
        Err(SecretsError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // In one step: there is always a key in place.
    fs::rename(&new, &path).map_err(io_err("write", &path))?;
    Ok(true)
}

fn read_backup_key(path: &Path) -> Result<BackupKey, SecretsError> {
    BackupKey::parse(&read_private(path)?).map_err(|_| SecretsError::BadBackupKey {
        source_name: path.display().to_string(),
    })
}

/// The backup key with this fingerprint, if it is on this server.
pub fn known_backup_key(
    env_key: Option<&SecretString>,
    dir: &Path,
    id: &str,
) -> Result<Option<BackupKey>, SecretsError> {
    let current = load_or_create_backup_key(env_key, dir)?;
    if current.id() == id {
        return Ok(Some(current));
    }
    // The fingerprint comes from a file and becomes part of a path.
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Ok(None);
    }
    let kept = [dir.join(BACKUP_KEY_FILE), waiting(dir, BACKUP_KEY_FILE, id)];
    Ok(kept
        .iter()
        .filter_map(|p| read_backup_key(p).ok())
        .find(|k| k.id() == id))
}

/// Writes a new key without ever leaving a partial or world-readable file:
/// it goes to a private temporary file first, is synced, and is then
/// hard-linked into place, which fails if another server won the race (we
/// then use that server's key).
fn create_key_file(dir: &Path, path: &Path) -> Result<(SecretKey, KeySource), SecretsError> {
    let key = SecretKey::generate()?;
    if create_private_file(dir, path, &key.to_base64())? {
        Ok((key, KeySource::Generated(path.to_path_buf())))
    } else {
        Ok((read_key_file(path)?, KeySource::File(path.to_path_buf())))
    }
}

/// Writes `text` to a new file only we can read; `false` when there is one
/// already.
fn create_private_file(dir: &Path, path: &Path, text: &str) -> Result<bool, SecretsError> {
    create_private_dir(dir)?;
    let mut tag = [0u8; 8];
    getrandom::fill(&mut tag).map_err(|e| SecretsError::Random(e.to_string()))?;
    let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.{tag}.tmp"));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    // Write the private temporary file; on failure, remove it and stop.
    let written = opts.open(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io_err("create", &tmp)(e));
    }
    let result = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match result {
        Ok(()) => {
            if let Ok(d) = File::open(dir) {
                let _ = d.sync_all();
            }
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(io_err("create", path)(e)),
    }
}

fn create_private_dir(dir: &Path) -> Result<(), SecretsError> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).map_err(io_err("create the folder", dir))
}

/// Seals and opens secrets with the master key. Cheap to share (wrap in an
/// `Arc`); has no interior state.
pub struct KeyRing {
    key: SecretKey,
    cipher: Aes256Gcm,
}

impl std::fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRing")
            .field("key_id", &self.key.key_id())
            .finish_non_exhaustive()
    }
}

impl KeyRing {
    /// A key ring for one key.
    pub fn new(key: SecretKey) -> Self {
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key.0));
        Self { key, cipher }
    }

    /// The key as base64, to seal it into an encrypted backup: without it the
    /// passwords in the database could not be read after a restore.
    pub(crate) fn for_backup(&self) -> Zeroizing<String> {
        self.key.to_base64()
    }

    /// The key's fingerprint, stored in the database to catch a wrong key.
    pub fn key_id(&self) -> String {
        self.key.key_id()
    }

    /// Encrypts `plaintext` for `context`. The result is
    /// `version (1) | key id (8) | nonce (12) | ciphertext and tag`.
    pub fn seal(&self, context: &str, plaintext: &[u8]) -> Result<Vec<u8>, SecretsError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| SecretsError::Random(e.to_string()))?;
        let key_id = self.key.key_id_bytes();
        let aad = associated_data(&key_id, context);
        let ct = self
            .cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| SecretsError::Open("encryption failed"))?;
        let mut out = Vec::with_capacity(HEADER_LEN + ct.len());
        out.push(FORMAT_V1);
        out.extend_from_slice(&key_id);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// The signer for `context`: HMAC-SHA256 with a key of its own, made
    /// from the master key.
    fn signer(&self, context: &str) -> Hmac<Sha256> {
        let keyed = |key: &[u8]| {
            // HMAC pads a short key with zeros to a block of 64 bytes.
            let mut block = Zeroizing::new([0u8; 64]);
            for (b, k) in block.iter_mut().zip(key) {
                *b = *k;
            }
            <Hmac<Sha256> as hmac::KeyInit>::new(&(*block).into())
        };
        let mut m = keyed(&*self.key.0);
        m.update(b"sentinel:sign:v1:");
        m.update(context.as_bytes());
        let key = Zeroizing::new(<[u8; 32]>::from(m.finalize().into_bytes()));
        keyed(&*key)
    }

    /// Signs `message`. A signature is good for this `context` only.
    pub fn sign(&self, context: &str, message: &[u8]) -> [u8; 32] {
        let mut m = self.signer(context);
        m.update(message);
        m.finalize().into_bytes().into()
    }

    /// Whether [`KeyRing::sign`] made this signature (in constant time).
    pub fn verify(&self, context: &str, message: &[u8], signature: &[u8]) -> bool {
        let mut m = self.signer(context);
        m.update(message);
        m.verify_slice(signature).is_ok()
    }

    /// Seals a string and returns base64, for JSON and text columns.
    pub fn seal_str(&self, context: &str, plaintext: &str) -> Result<String, SecretsError> {
        Ok(B64.encode(self.seal(context, plaintext.as_bytes())?))
    }

    /// Decrypts a value sealed by [`KeyRing::seal`] for the same context.
    pub fn open(&self, context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SecretsError> {
        if sealed.len() < HEADER_LEN + TAG_LEN {
            return Err(SecretsError::Open("too short"));
        }
        if sealed[0] != FORMAT_V1 {
            return Err(SecretsError::Open("unknown format version"));
        }
        let key_id = &sealed[1..1 + KEY_ID_LEN];
        if key_id != self.key.key_id_bytes() {
            return Err(SecretsError::Open("sealed with a different key"));
        }
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&sealed[1 + KEY_ID_LEN..HEADER_LEN]);
        let aad = associated_data(key_id, context);
        self.cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &sealed[HEADER_LEN..],
                    aad: &aad,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SecretsError::Open("damaged, or stored for another field"))
    }

    /// Opens a base64 value from [`KeyRing::seal_str`].
    pub fn open_str(&self, context: &str, sealed_b64: &str) -> Result<SecretString, SecretsError> {
        let sealed = B64
            .decode(sealed_b64)
            .map_err(|_| SecretsError::Open("not base64"))?;
        let plain = self.open(context, &sealed)?;
        let text = String::from_utf8(plain.to_vec()).map_err(|e| {
            let mut bytes = e.into_bytes();
            bytes.zeroize();
            SecretsError::Open("not text")
        })?;
        Ok(SecretString::from(text))
    }
}

/// Associated data: format, key id and context, length-prefixed so two
/// different (key id, context) pairs can never produce the same bytes.
fn associated_data(key_id: &[u8], context: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(1 + KEY_ID_LEN + 4 + context.len());
    aad.push(FORMAT_V1);
    aad.extend_from_slice(key_id);
    aad.extend_from_slice(&u32::try_from(context.len()).unwrap_or(u32::MAX).to_be_bytes());
    aad.extend_from_slice(context.as_bytes());
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> KeyRing {
        KeyRing::new(SecretKey::generate().expect("rng"))
    }

    #[test]
    fn signatures_are_for_one_context_and_key() {
        let ring = |n: u8| KeyRing::new(SecretKey(Zeroizing::new([n; 32])));
        let s = ring(1).sign("a", b"text");
        assert!(ring(1).verify("a", b"text", &s));
        assert!(!ring(1).verify("b", b"text", &s));
        assert!(!ring(1).verify("a", b"texts", &s));
        assert!(!ring(2).verify("a", b"text", &s));
        assert!(!ring(1).verify("a", b"text", &s[..31]));
        assert!(!ring(1).verify("a", b"text", b""));
    }

    #[test]
    fn seal_and_open_round_trip() -> anyhow::Result<()> {
        let r = ring();
        let sealed = r.seal_str("setting:smtp.password", "correct horse battery staple")?;
        let opened = r.open_str("setting:smtp.password", &sealed)?;
        assert_eq!(opened.expose_secret(), "correct horse battery staple");
        Ok(())
    }

    #[test]
    fn every_seal_uses_a_fresh_nonce() -> anyhow::Result<()> {
        let r = ring();
        assert_ne!(r.seal("c", b"same")?, r.seal("c", b"same")?);
        Ok(())
    }

    #[test]
    fn a_value_does_not_open_in_another_context() -> anyhow::Result<()> {
        let r = ring();
        let sealed = r.seal("credential:1:password", b"secret")?;
        assert!(r.open("credential:2:password", &sealed).is_err());
        Ok(())
    }

    #[test]
    fn a_value_does_not_open_with_another_key() -> anyhow::Result<()> {
        let sealed = ring().seal("c", b"secret")?;
        let err = ring().open("c", &sealed).expect_err("other key");
        assert!(err.to_string().contains("different key"), "{err}");
        Ok(())
    }

    #[test]
    fn tampering_is_detected() -> anyhow::Result<()> {
        let r = ring();
        let sealed = r.seal("c", b"secret")?;
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 0x01;
            assert!(r.open("c", &bad).is_err(), "byte {i} flipped but opened");
        }
        assert!(r.open("c", &sealed[..sealed.len() - 1]).is_err());
        assert!(r.open("c", &[]).is_err());
        Ok(())
    }

    #[test]
    fn debug_output_never_shows_the_key() -> anyhow::Result<()> {
        let key = SecretKey::generate()?;
        let b64 = key.to_base64();
        let r = KeyRing::new(SecretKey::from_base64(&b64, "test")?);
        for text in [format!("{key:?}"), format!("{r:?}")] {
            assert!(!text.contains(b64.as_str()), "{text}");
            assert!(text.contains(&r.key_id()), "{text}");
        }
        Ok(())
    }

    #[test]
    fn bad_keys_are_refused_without_echoing_them() {
        for bad in ["", "not base64!", "c2hvcnQ=", &B64.encode([7u8; 33])] {
            let err = SecretKey::from_base64(bad, "SENTINEL_SECRET_KEY").expect_err(bad);
            let msg = err.to_string();
            assert!(msg.contains("SENTINEL_SECRET_KEY"), "{msg}");
            if !bad.is_empty() {
                assert!(!msg.contains(bad), "{msg}");
            }
        }
    }

    #[test]
    fn key_file_is_generated_once_with_private_permissions() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let secrets = dir.path().join("secrets");
        let (k1, src1) = load_or_create_key(None, &secrets)?;
        assert_eq!(src1, KeySource::Generated(secrets.join(KEY_FILE)));
        let (k2, src2) = load_or_create_key(None, &secrets)?;
        assert_eq!(src2, KeySource::File(secrets.join(KEY_FILE)));
        assert_eq!(k1.key_id(), k2.key_id(), "second start must reuse the key");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode =
                |p: &Path| -> std::io::Result<u32> { Ok(fs::metadata(p)?.permissions().mode() & 0o777) };
            assert_eq!(mode(&secrets.join(KEY_FILE))?, 0o600);
            assert_eq!(mode(&secrets)?, 0o700);
        }
        // No temporary files are left behind.
        let names: Vec<_> = fs::read_dir(&secrets)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()?;
        assert_eq!(names, vec![std::ffi::OsString::from(KEY_FILE)]);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_readable_key_file_is_refused() -> anyhow::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        load_or_create_key(None, dir.path())?;
        let path = dir.path().join(KEY_FILE);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
        let err = load_or_create_key(None, dir.path()).expect_err("must refuse");
        assert!(err.to_string().contains("chmod 600"), "{err}");
        Ok(())
    }

    #[test]
    fn env_key_wins_and_touches_no_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let secrets = dir.path().join("never-created");
        let k = SecretString::from(B64.encode([9u8; 32]));
        let (key, src) = load_or_create_key(Some(&k), &secrets)?;
        assert_eq!(src, KeySource::Env);
        assert!(!secrets.exists());
        assert_eq!(
            key.key_id(),
            SecretKey::from_base64(k.expose_secret(), "x")?.key_id()
        );
        Ok(())
    }

    #[test]
    fn the_database_says_which_keys_count() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let secret = || anyhow::Ok(load_or_create_key(None, dir)?.0.key_id());
        let backup = || anyhow::Ok(load_or_create_backup_key(None, dir)?.id());
        let (old, old_backup) = (secret()?, backup()?);
        let (key, backup_key) = (SecretKey::generate()?, BackupKey::generate()?);
        let (new, new_backup) = (key.key_id(), backup_key.id());

        // A restore that failed leaves nothing.
        lay_ready(dir, &key, &backup_key)?.remove();
        assert_eq!(fs::read_dir(dir)?.count(), 2);

        let _kept = lay_ready(dir, &key, &backup_key)?;
        assert!(!adopt(dir, Some(&old), Some(&old_backup))?);
        assert!(!adopt(dir, None, Some("../x"))?);
        assert_eq!((secret()?, backup()?), (old.clone(), old_backup.clone()));

        assert!(adopt(dir, Some(&new), Some(&new_backup))?);
        assert_eq!((secret()?, backup()?), (new.clone(), new_backup.clone()));
        assert!(known_backup_key(None, dir, &old_backup)?.is_some());
        assert!(known_backup_key(None, dir, "0000")?.is_none());

        // And back.
        assert!(adopt(dir, Some(&old), Some(&old_backup))?);
        assert_eq!((secret()?, backup()?), (old, old_backup));
        assert!(known_backup_key(None, dir, &new_backup)?.is_some());

        // On an empty server there may be no keys yet.
        let empty = tempfile::tempdir()?;
        lay_ready(empty.path(), &key, &backup_key)?;
        assert!(adopt(empty.path(), Some(&new), Some(&new_backup))?);
        assert_eq!(load_or_create_key(None, empty.path())?.0.key_id(), new);
        Ok(())
    }

    #[test]
    fn concurrent_first_starts_agree_on_one_key() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let ids: Vec<String> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|_| s.spawn(|| load_or_create_key(None, &path).map(|(k, _)| k.key_id())))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("thread"))
                .collect::<Result<_, _>>()
        })?;
        assert!(ids.windows(2).all(|w| w[0] == w[1]), "{ids:?}");
        Ok(())
    }
}
