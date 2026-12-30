//! The signed envelope of every message between agent and server.
//!
//! ```text
//!  0  "SNTL"          magic
//!  4  protocol        1
//!  5  kind            what is inside; answers have the top bit set
//!  6  packing         0 as it is, 1 deflate
//!  7  0               not used yet
//!  8  sender's key    32 bytes, Ed25519
//! 40  run             made up when the agent starts
//! 48  number          goes up with every message; an answer repeats both
//! 56  time            the sender's clock, milliseconds since 1970
//! 64  content         JSON
//! -64 signature       over a fixed text, the receiver's key and all above
//! ```
//!
//! Numbers are big-endian. The receiver's key is signed but not sent: a report
//! made for one server means nothing to another.

use std::fmt;
use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use zeroize::Zeroizing;

use super::messages::{Answer, Ask, Message};

/// The protocol of this build.
pub const PROTOCOL: u8 = 1;
/// The oldest one it still understands.
pub const OLDEST_PROTOCOL: u8 = 1;
/// The largest frame, as it is sent.
pub const MAX_FRAME: usize = 1 << 20;
/// The largest content, unpacked.
pub const MAX_CONTENT: usize = 8 << 20;

const MAGIC: &[u8; 4] = b"SNTL";
const SIGNED_FOR: &[u8] = b"sentinel agent protocol\0";
const HEADER: usize = 64;
const SIGNATURE: usize = 64;
/// Content smaller than this is sent as it is.
const WORTH_PACKING: usize = 1024;

/// What is wrong with a frame.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("this is not a message of Sentinel")]
    NotAFrame,
    #[error("protocol {0} is not supported")]
    Protocol(u8),
    #[error("the message is too large")]
    TooLarge,
    #[error("the signature is wrong")]
    Signature,
    #[error("this is the answer to something else")]
    OtherAnswer,
    #[error("the content is of another kind")]
    Kind,
    #[error("the content cannot be read: {0}")]
    Content(String),
}

/// The public half of a key pair: who an agent or a server is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PublicKey(pub [u8; 32]);

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({self})")
    }
}

impl std::str::FromStr for PublicKey {
    type Err = FrameError;

    fn from_str(text: &str) -> Result<Self, FrameError> {
        let bytes = URL_SAFE_NO_PAD.decode(text).ok();
        bytes
            .and_then(|b| b.try_into().ok())
            .map(Self)
            .ok_or_else(|| FrameError::Content("not a key".to_owned()))
    }
}

/// A key pair. The private half is wiped from memory when it is dropped.
pub struct KeyPair(SigningKey);

impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyPair({})", self.public())
    }
}

impl KeyPair {
    /// A new one, from the system's random numbers.
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut secret = Zeroizing::new([0; 32]);
        getrandom::fill(secret.as_mut())?;
        Ok(Self::from_secret(&secret))
    }

    /// One that was kept.
    pub fn from_secret(secret: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(secret))
    }

    /// The private half, to keep.
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// The public half.
    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key().to_bytes())
    }
}

/// What is known of a message without reading its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub protocol: u8,
    pub kind: u8,
    /// Who sent it.
    pub sender: PublicKey,
    /// Which start of the agent it is from.
    pub run: u64,
    /// Goes up with every message.
    pub number: u64,
    /// The sender's clock, milliseconds since 1970.
    pub time: i64,
}

/// Which message this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub run: u64,
    pub number: u64,
    pub time: i64,
}

/// Signs a message of the agent for the server with the key `to`.
pub fn seal<A: Ask>(
    from: &KeyPair,
    to: &PublicKey,
    stamp: Stamp,
    message: &A,
) -> Result<Vec<u8>, FrameError> {
    let header = Header {
        protocol: PROTOCOL,
        kind: A::KIND,
        sender: from.public(),
        run: stamp.run,
        number: stamp.number,
        time: stamp.time,
    };
    write(from, to, header, message)
}

/// Signs the server's answer to `asked`, in the protocol of the one who asked.
pub fn seal_answer<A: Ask>(
    from: &KeyPair,
    asked: &Header,
    time: i64,
    answer: &Answer<A::Reply>,
) -> Result<Vec<u8>, FrameError> {
    let header = Header {
        kind: asked.kind | ANSWER,
        sender: from.public(),
        time,
        ..*asked
    };
    write(from, &asked.sender, header, answer)
}

/// Set in the kind of an answer.
const ANSWER: u8 = 0x80;

fn write<M: Message>(
    from: &KeyPair,
    to: &PublicKey,
    header: Header,
    message: &M,
) -> Result<Vec<u8>, FrameError> {
    let content_error = |e: &dyn fmt::Display| FrameError::Content(e.to_string());
    message.check().map_err(|e| content_error(&e))?;
    let content = serde_json::to_vec(message).map_err(|e| content_error(&e))?;
    if content.len() > MAX_CONTENT {
        return Err(FrameError::TooLarge);
    }
    let pack = content.len() >= WORTH_PACKING;

    let mut frame = Vec::with_capacity(HEADER + content.len().min(MAX_FRAME) + SIGNATURE);
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&[header.protocol, header.kind, u8::from(pack), 0]);
    frame.extend_from_slice(&header.sender.0);
    frame.extend_from_slice(&header.run.to_be_bytes());
    frame.extend_from_slice(&header.number.to_be_bytes());
    frame.extend_from_slice(&header.time.to_be_bytes());
    if pack {
        let mut packer = DeflateEncoder::new(frame, Compression::fast());
        packer.write_all(&content).map_err(|e| content_error(&e))?;
        frame = packer.finish().map_err(|e| content_error(&e))?;
    } else {
        frame.extend_from_slice(&content);
    }
    if frame.len() + SIGNATURE > MAX_FRAME {
        return Err(FrameError::TooLarge);
    }
    let signature = from.0.sign(&signed(to, &frame));
    frame.extend_from_slice(&signature.to_bytes());
    Ok(frame)
}

/// What a signature is over.
fn signed(to: &PublicKey, frame: &[u8]) -> Vec<u8> {
    [SIGNED_FOR, &to.0, frame].concat()
}

/// A message whose signature nobody has checked. It says who claims to have
/// sent it, so that the server can look that agent up.
#[derive(Debug, Clone, Copy)]
pub struct Unverified<'a> {
    header: Header,
    packed: bool,
    frame: &'a [u8],
    signature: [u8; SIGNATURE],
}

impl<'a> Unverified<'a> {
    /// Takes a frame apart. Cheap, and reads none of the content.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, FrameError> {
        if bytes.len() > MAX_FRAME {
            return Err(FrameError::TooLarge);
        }
        if !bytes.starts_with(MAGIC) {
            return Err(FrameError::NotAFrame);
        }
        // Before anything else: another protocol may look different after this.
        let protocol = *bytes.get(4).ok_or(FrameError::NotAFrame)?;
        if !(OLDEST_PROTOCOL..=PROTOCOL).contains(&protocol) {
            return Err(FrameError::Protocol(protocol));
        }
        let (frame, signature) = bytes
            .split_last_chunk::<SIGNATURE>()
            .ok_or(FrameError::NotAFrame)?;
        let packed = match (frame.get(6), frame.get(7)) {
            (Some(0), Some(0)) => false,
            (Some(1), Some(0)) => true,
            _ => return Err(FrameError::NotAFrame),
        };
        let header = Header {
            protocol,
            kind: frame[5],
            sender: PublicKey(at(frame, 8)?),
            run: u64::from_be_bytes(at(frame, 40)?),
            number: u64::from_be_bytes(at(frame, 48)?),
            time: i64::from_be_bytes(at(frame, 56)?),
        };
        Ok(Self {
            header,
            packed,
            frame,
            signature: *signature,
        })
    }

    /// What it claims to be. Nothing here is certain yet.
    pub fn claims(&self) -> &Header {
        &self.header
    }

    /// Checks that the sender it names signed it, for the one with the key
    /// `me`. Whether that sender is known, and the number is a new one, is for
    /// the caller to check **before** reading the content.
    pub fn verify(self, me: &PublicKey) -> Result<Verified<'a>, FrameError> {
        let key = VerifyingKey::from_bytes(&self.header.sender.0).map_err(|_| FrameError::Signature)?;
        // Strict: refuses keys and signatures that fit more than one message.
        key.verify_strict(&signed(me, self.frame), &Signature::from_bytes(&self.signature))
            .map_err(|_| FrameError::Signature)?;
        Ok(Verified(self))
    }
}

fn at<const N: usize>(frame: &[u8], from: usize) -> Result<[u8; N], FrameError> {
    frame
        .get(from..)
        .and_then(|rest| rest.first_chunk::<N>())
        .copied()
        .ok_or(FrameError::NotAFrame)
}

/// A message that its sender really signed.
#[derive(Debug, Clone, Copy)]
pub struct Verified<'a>(Unverified<'a>);

impl Verified<'_> {
    pub fn header(&self) -> &Header {
        &self.0.header
    }

    /// Reads what an agent asks.
    pub fn read<A: Ask>(&self) -> Result<A, FrameError> {
        self.content(A::KIND)
    }

    fn content<M: Message>(&self, kind: u8) -> Result<M, FrameError> {
        if self.0.header.kind != kind {
            return Err(FrameError::Kind);
        }
        let sent = &self.0.frame[HEADER..];
        let message: M = if self.0.packed {
            // A few kilobytes can unpack to gigabytes: stop at the limit.
            let mut content = Vec::new();
            DeflateDecoder::new(sent)
                .take(MAX_CONTENT as u64 + 1)
                .read_to_end(&mut content)
                .map_err(|e| FrameError::Content(e.to_string()))?;
            if content.len() > MAX_CONTENT {
                return Err(FrameError::TooLarge);
            }
            serde_json::from_slice(&content)
        } else {
            serde_json::from_slice(sent)
        }
        .map_err(|e| FrameError::Content(e.to_string()))?;
        message.check().map_err(|e| FrameError::Content(e.to_string()))?;
        Ok(message)
    }
}

/// Reads the server's answer to `asked`, a message of this agent. Refuses what
/// another key signed, and an earlier or another message's answer.
pub fn open_answer<A: Ask>(
    bytes: &[u8],
    server: &PublicKey,
    asked: &Header,
) -> Result<(Header, Answer<A::Reply>), FrameError> {
    let answer = Unverified::parse(bytes)?;
    if answer.claims().sender != *server {
        return Err(FrameError::Signature);
    }
    let answer = answer.verify(&asked.sender)?;
    let header = *answer.header();
    if (header.run, header.number) != (asked.run, asked.number) {
        return Err(FrameError::OtherAnswer);
    }
    Ok((header, answer.content(A::KIND | ANSWER)?))
}
