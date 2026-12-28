//! The backup file.
//!
//! ```text
//! magic (8) | header length (4, big endian) | header (JSON) | salt (32)
//! chunk 0 | chunk 1 | ... | last chunk
//! ```
//!
//! The header can be read without the key, so a list of backups says what
//! each one is; it is protected against changes all the same. Each file has
//! its own key, made from the backup key, the salt and the header. The rest is
//! encrypted with AES-256-GCM in chunks of 1 MiB. A chunk's nonce holds its
//! number and whether it is the last, so chunks cannot be swapped, dropped
//! or cut off without it showing (the STREAM construction).
//!
//! Inside are the install's secret key, without which stored passwords could
//! not be read after a restore, and then `pg_dump`'s output as it is.

use std::io::{BufReader, Read, Write};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::BackupError;
use crate::key::BackupKey;

const MAGIC: &[u8; 8] = b"SNTLBKUP";
/// The format this version writes, and the newest it reads.
pub const FORMAT: u32 = 1;
const SALT: usize = 32;
const TAG: usize = 16;
const CHUNK: usize = 1024 * 1024;
const MAX_HEADER: usize = 64 * 1024;

/// Why a backup was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// By the clock.
    Nightly,
    /// Somebody asked for it.
    Manual,
    /// Sentinel was about to change its database for a new version.
    Update,
}

impl Reason {
    /// The word in file names and lists.
    pub fn word(self) -> &'static str {
        match self {
            Self::Nightly => "nightly",
            Self::Manual => "manual",
            Self::Update => "update",
        }
    }
}

/// What a backup holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Contents {
    /// Everything: settings, problems and measurements.
    Full,
    /// What people set up, without problems and measurements.
    Settings,
}

impl Contents {
    /// The word in settings and commands.
    pub fn word(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Settings => "settings",
        }
    }

    /// Reads [`Contents::word`].
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Full, Self::Settings]
            .into_iter()
            .find(|c| c.word() == word)
    }
}

/// What anyone holding the file can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// [`FORMAT`] of the version that wrote it.
    pub format: u32,
    /// Unix seconds.
    pub created_at: i64,
    /// Why it was made.
    pub reason: Reason,
    /// What it holds.
    pub contents: Contents,
    /// The Sentinel that made it.
    pub sentinel: String,
    /// The newest migration of the database.
    pub schema: i64,
    /// PostgreSQL's version.
    pub postgres: String,
    /// TimescaleDB's version. A restore needs exactly this one.
    pub timescale: String,
    /// Fingerprint of the backup key it needs.
    pub backup_key_id: String,
}

/// What only the key opens, next to the database.
#[derive(Serialize, Deserialize)]
pub struct Sealed {
    /// The install's secret key in base64.
    pub secret_key: Zeroizing<String>,
}

fn file_key(key: &BackupKey, head: &[u8], salt: &[u8]) -> Result<Aes256Gcm, BackupError> {
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key.bytes()).map_err(|_| BackupError::WrongKeyOrDamaged)?;
    mac.update(b"sentinel backup file\0");
    mac.update(salt);
    mac.update(&Sha256::digest(head));
    let k = Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()));
    Ok(Aes256Gcm::new(&Key::<Aes256Gcm>::from(*k)))
}

fn nonce(number: u64, last: bool) -> Nonce<aes_gcm::aead::consts::U12> {
    let mut n = [0_u8; 12];
    n[0] = u8::from(last);
    n[4..].copy_from_slice(&number.to_be_bytes());
    Nonce::from(n)
}

fn head_of(header: &Header) -> Result<Vec<u8>, BackupError> {
    let json = serde_json::to_vec(header).map_err(|_| BackupError::NotABackup)?;
    let len = u32::try_from(json.len()).map_err(|_| BackupError::NotABackup)?;
    Ok([MAGIC.as_slice(), &len.to_be_bytes(), &json].concat())
}

/// Encrypts what is written to it. Call [`Writer::finish`] at the end: a file
/// without its last chunk does not open.
pub struct Writer<W: Write> {
    out: W,
    cipher: Aes256Gcm,
    buffer: Zeroizing<Vec<u8>>,
    number: u64,
}

impl<W: Write> Writer<W> {
    /// Writes the header and what is sealed beside the database.
    pub fn new(mut out: W, key: &BackupKey, header: &Header, sealed: &Sealed) -> Result<Self, BackupError> {
        let mut salt = [0_u8; SALT];
        getrandom::fill(&mut salt).map_err(|e| BackupError::Random(e.to_string()))?;
        let head = head_of(header)?;
        let cipher = file_key(key, &head, &salt)?;
        let io = |source| BackupError::Io {
            action: "write",
            path: "the backup".to_owned(),
            source,
        };
        out.write_all(&head).map_err(io)?;
        out.write_all(&salt).map_err(io)?;
        let mut w = Self {
            out,
            cipher,
            buffer: Zeroizing::new(Vec::with_capacity(CHUNK)),
            number: 0,
        };
        let inner = Zeroizing::new(serde_json::to_vec(sealed).map_err(|_| BackupError::NotABackup)?);
        let len = u32::try_from(inner.len()).map_err(|_| BackupError::NotABackup)?;
        w.write_all(&len.to_be_bytes()).map_err(io)?;
        w.write_all(&inner).map_err(io)?;
        Ok(w)
    }

    fn chunk(&mut self, last: bool) -> std::io::Result<()> {
        let sealed = self
            .cipher
            .encrypt(&nonce(self.number, last), self.buffer.as_slice())
            .map_err(|_| std::io::Error::other("encryption failed"))?;
        self.out.write_all(&sealed)?;
        self.buffer.clear();
        self.number += 1;
        Ok(())
    }

    /// Writes the last chunk and gives the file back.
    pub fn finish(mut self) -> std::io::Result<W> {
        self.chunk(true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        // A full buffer waits for more, so that the last chunk is known.
        if self.buffer.len() == CHUNK && !data.is_empty() {
            self.chunk(false)?;
        }
        let n = data.len().min(CHUNK - self.buffer.len());
        self.buffer.extend_from_slice(&data[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn read_error(e: std::io::Error) -> BackupError {
    // What `Reader` itself found wrong.
    let e = match e.downcast::<BackupError>() {
        Ok(ours) => return ours,
        Err(e) => e,
    };
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        return BackupError::CutOff;
    }
    BackupError::Io {
        action: "read",
        path: "the backup".to_owned(),
        source: e,
    }
}

fn read_head(input: &mut impl Read) -> Result<(Header, Vec<u8>), BackupError> {
    let not_ours = |_| BackupError::NotABackup;
    let mut start = [0_u8; 12];
    input.read_exact(&mut start).map_err(not_ours)?;
    let len = u32::from_be_bytes([start[8], start[9], start[10], start[11]]) as usize;
    if start[..8] != MAGIC[..] || len > MAX_HEADER {
        return Err(BackupError::NotABackup);
    }
    let mut json = vec![0_u8; len];
    input.read_exact(&mut json).map_err(not_ours)?;
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    let f: Format = serde_json::from_slice(&json).map_err(|_| BackupError::NotABackup)?;
    if f.format > FORMAT {
        return Err(BackupError::TooNew);
    }
    let header = serde_json::from_slice(&json).map_err(|_| BackupError::NotABackup)?;
    Ok((header, [start.as_slice(), &json].concat()))
}

/// Reads only the header, without the key. What it says is not checked: that
/// takes the key.
pub fn peek(mut input: impl Read) -> Result<Header, BackupError> {
    read_head(&mut input).map(|(h, _)| h)
}

/// Decrypts a backup: after [`Reader::open`] it gives `pg_dump`'s output.
/// Nothing is handed out that was not checked first. Only an end of file
/// (`Ok(0)`) says that the whole file was there.
pub struct Reader<R: Read> {
    input: BufReader<R>,
    cipher: Aes256Gcm,
    plain: Zeroizing<Vec<u8>>,
    at: usize,
    number: u64,
    done: bool,
    /// What it says about itself.
    pub header: Header,
}

/// Fills `buf` as far as the input goes.
fn fill(input: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match input.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(m) => n += m,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

impl<R: Read> Reader<R> {
    /// Opens a backup and gives what is sealed beside the database.
    pub fn open(input: R, key: &BackupKey) -> Result<(Self, Sealed), BackupError> {
        let mut input = BufReader::with_capacity(CHUNK + TAG + 1, input);
        let (header, head) = read_head(&mut input)?;
        let mut salt = [0_u8; SALT];
        input.read_exact(&mut salt).map_err(read_error)?;
        let mut r = Self {
            cipher: file_key(key, &head, &salt)?,
            input,
            plain: Zeroizing::new(Vec::new()),
            at: 0,
            number: 0,
            done: false,
            header,
        };
        r.next_chunk()?;
        let mut len = [0_u8; 4];
        r.read_exact(&mut len).map_err(|_| BackupError::CutOff)?;
        let len = u32::from_be_bytes(len) as usize;
        if len > MAX_HEADER {
            return Err(BackupError::WrongKeyOrDamaged);
        }
        let mut inner = Zeroizing::new(vec![0_u8; len]);
        r.read_exact(&mut inner).map_err(|_| BackupError::CutOff)?;
        let sealed = serde_json::from_slice(&inner).map_err(|_| BackupError::WrongKeyOrDamaged)?;
        Ok((r, sealed))
    }

    fn next_chunk(&mut self) -> Result<(), BackupError> {
        let mut sealed = vec![0_u8; CHUNK + TAG];
        let n = fill(&mut self.input, &mut sealed).map_err(read_error)?;
        sealed.truncate(n);
        let last = n < CHUNK + TAG
            || std::io::BufRead::fill_buf(&mut self.input)
                .map_err(read_error)?
                .is_empty();
        let payload = Payload::from(sealed.as_slice());
        match self.cipher.decrypt(&nonce(self.number, last), payload) {
            Ok(plain) => self.plain = Zeroizing::new(plain),
            // A chunk that opens as "not the last" where the file ends: the
            // rest is missing.
            Err(_)
                if last
                    && self
                        .cipher
                        .decrypt(&nonce(self.number, false), sealed.as_slice())
                        .is_ok() =>
            {
                return Err(BackupError::CutOff);
            }
            // The first chunk tells whether the key is right; after it, only
            // a damaged or shortened file is left.
            Err(_) if last && self.number > 0 => return Err(BackupError::CutOff),
            Err(_) => return Err(BackupError::WrongKeyOrDamaged),
        }
        self.at = 0;
        self.number += 1;
        self.done = last;
        Ok(())
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.plain.len() {
            if self.done || buf.is_empty() {
                return Ok(0);
            }
            self.next_chunk()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        }
        let n = buf.len().min(self.plain.len() - self.at);
        buf[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(key: &BackupKey) -> Header {
        Header {
            format: FORMAT,
            created_at: 1_798_000_000,
            reason: Reason::Nightly,
            contents: Contents::Full,
            sentinel: "2.0.0".to_owned(),
            schema: 85,
            postgres: "16.4".to_owned(),
            timescale: "2.30.1".to_owned(),
            backup_key_id: key.id(),
        }
    }

    fn sealed() -> Sealed {
        Sealed {
            secret_key: Zeroizing::new("the secret key".to_owned()),
        }
    }

    fn made(key: &BackupKey, data: &[u8]) -> anyhow::Result<Vec<u8>> {
        let mut w = Writer::new(Vec::new(), key, &header(key), &sealed())?;
        w.write_all(data)?;
        Ok(w.finish()?)
    }

    fn read(key: &BackupKey, file: &[u8]) -> anyhow::Result<Vec<u8>> {
        let (mut r, s) = Reader::open(file, key)?;
        assert_eq!(s.secret_key.as_str(), "the secret key");
        let mut out = Vec::new();
        r.read_to_end(&mut out)?;
        Ok(out)
    }

    /// How much fits beside the sealed part in the first chunk.
    fn room() -> anyhow::Result<usize> {
        Ok(CHUNK - 4 - serde_json::to_vec(&sealed())?.len())
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| u8::try_from(i % 251).unwrap_or(0)).collect()
    }

    #[test]
    fn every_size_comes_back_as_it_was() -> anyhow::Result<()> {
        let key = BackupKey::generate()?;
        let r = room()?;
        for n in [
            0,
            1,
            r - 1,
            r,
            r + 1,
            r + CHUNK - 1,
            r + CHUNK,
            r + CHUNK + 1,
            3 * CHUNK,
        ] {
            let d = data(n);
            assert!(read(&key, &made(&key, &d)?)? == d, "{n} bytes");
        }
        Ok(())
    }

    #[test]
    fn the_header_reads_without_the_key() -> anyhow::Result<()> {
        let key = BackupKey::generate()?;
        let file = made(&key, b"data")?;
        assert_eq!(peek(file.as_slice())?, header(&key));
        assert!(!file.windows(10).any(|w| w == b"secret key"));
        assert!(matches!(
            peek(&b"PGDMP..............."[..]),
            Err(BackupError::NotABackup)
        ));
        assert!(matches!(peek(&b""[..]), Err(BackupError::NotABackup)));
        let mut newer = header(&key);
        newer.format = FORMAT + 1;
        assert!(matches!(
            peek(head_of(&newer)?.as_slice()),
            Err(BackupError::TooNew)
        ));
        Ok(())
    }

    #[test]
    fn another_key_opens_nothing() -> anyhow::Result<()> {
        let file = made(&BackupKey::generate()?, b"data")?;
        let err = Reader::open(file.as_slice(), &BackupKey::generate()?).map(|_| ());
        assert!(matches!(err, Err(BackupError::WrongKeyOrDamaged)));
        Ok(())
    }

    #[test]
    fn a_changed_byte_shows() -> anyhow::Result<()> {
        let key = BackupKey::generate()?;
        let file = made(&key, &data(CHUNK + 5000))?;
        // The header, the salt, both chunks.
        let spots = (12..500).step_by(7).chain((500..file.len()).step_by(60_013));
        for i in spots {
            let mut bad = file.clone();
            bad[i] ^= 1;
            assert!(read(&key, &bad).is_err(), "byte {i} changed and it still opened");
        }
        Ok(())
    }

    #[test]
    fn a_missing_end_shows() -> anyhow::Result<()> {
        let key = BackupKey::generate()?;
        let file = made(&key, &data(3 * CHUNK))?;
        for cut in [1, 100, CHUNK, 2 * CHUNK] {
            let err = read(&key, &file[..file.len() - cut]).expect_err("cut off");
            assert!(err.to_string().contains("cut off"), "{cut}: {err}");
        }
        // Exactly between two chunks.
        let last = CHUNK - room()? + TAG;
        let err = read(&key, &file[..file.len() - last]).expect_err("cut off");
        assert!(err.to_string().contains("cut off"), "{err}");
        // And something added.
        let mut longer = file;
        longer.push(0);
        assert!(read(&key, &longer).is_err());
        Ok(())
    }

    #[test]
    fn chunks_cannot_change_places() -> anyhow::Result<()> {
        let key = BackupKey::generate()?;
        let mut file = made(&key, &data(4 * CHUNK))?;
        // Five chunks, the last one short.
        let first = file.len() - (CHUNK - room()? + TAG) - 4 * (CHUNK + TAG);
        let (a, b) = (first + CHUNK + TAG, first + 2 * (CHUNK + TAG));
        let second = file[a..b].to_vec();
        file.copy_within(b..b + CHUNK + TAG, a);
        file[b..b + CHUNK + TAG].copy_from_slice(&second);
        assert!(read(&key, &file).is_err());
        Ok(())
    }
}
