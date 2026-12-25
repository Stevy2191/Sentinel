//! S3 storage: Amazon's, or anything that speaks the same (MinIO, Wasabi,
//! Backblaze B2, Cloudflare R2).

use std::fmt;
use std::path::Path;
use std::time::Duration;

use reqwest::header::ETAG;
use reqwest::{Client, Method, Response};
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, DeleteObject, ListObjectsV2,
    S3Action, UploadPart,
};
use rusty_s3::{Bucket, Credentials, UrlStyle};
use tokio::io::AsyncReadExt;
use url::Url;

use crate::{Copy, OffsiteError, folder};

/// How long a signed address works; each is used at once.
const SIGNED: Duration = Duration::from_secs(900);
/// A request that says or asks something.
const ASK: Duration = Duration::from_secs(30);
/// A request that carries a part of the file.
const CARRY: Duration = Duration::from_secs(600);
/// The smallest part. S3 allows 10,000 of them, of 5 MiB and more.
const PART: u64 = 16 * 1024 * 1024;
const MOST_PARTS: u64 = 9_000;

/// A folder in a bucket, and the key for it.
#[derive(Clone)]
pub struct S3 {
    bucket: Bucket,
    folder: String,
    credentials: Credentials,
    client: Client,
}

impl fmt::Debug for S3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S3({})", self.describe())
    }
}

impl S3 {
    /// `client` must not follow redirects. `endpoint` is the address of the
    /// service, without the bucket.
    pub fn new(
        client: Client,
        endpoint: &str,
        region: &str,
        bucket: &str,
        folder_in: &str,
        key_id: &str,
        secret: &str,
    ) -> Result<Self, OffsiteError> {
        let endpoint: Url = endpoint
            .trim()
            .parse()
            .map_err(|_| OffsiteError::new("the address of the S3 storage starts with https://"))?;
        if bucket.trim().is_empty() || key_id.trim().is_empty() || secret.trim().is_empty() {
            return Err(OffsiteError::new("S3 needs a bucket, a key ID and a secret key"));
        }
        let region = match region.trim() {
            "" => "us-east-1",
            r => r,
        };
        let bucket = Bucket::new(
            endpoint,
            UrlStyle::Path,
            bucket.trim().to_owned(),
            region.to_owned(),
        )
        .map_err(|e| OffsiteError::new(format!("the address of the S3 storage does not work: {e}")))?;
        Ok(Self {
            bucket,
            folder: folder(folder_in),
            credentials: Credentials::new(key_id.trim(), secret.trim()),
            client,
        })
    }

    pub(crate) fn describe(&self) -> String {
        let host = self.bucket.base_url().host_str().unwrap_or_default();
        let mut out = format!("{} at {host}", self.bucket.name());
        if !self.folder.is_empty() {
            out = format!("{}/{} at {host}", self.bucket.name(), self.folder);
        }
        out
    }

    fn at(&self, name: &str) -> String {
        if self.folder.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", self.folder)
        }
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        body: Vec<u8>,
        limit: Duration,
    ) -> Result<Response, OffsiteError> {
        let r = self.client.request(method, url).body(body).timeout(limit);
        // The address holds the signature: it stays out of the error.
        let res = r.send().await.map_err(|e| {
            let e = e.without_url();
            let mut cause: &dyn std::error::Error = &e;
            while let Some(next) = cause.source() {
                cause = next;
            }
            OffsiteError::new(format!("{} cannot be reached: {cause}", self.describe()))
        })?;
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status().as_u16();
        let said = res.text().await.unwrap_or_default();
        Err(self.refused(status, &said))
    }

    fn refused(&self, status: u16, said: &str) -> OffsiteError {
        let of = |tag| inside(said, tag);
        let at = self.describe();
        OffsiteError::new(match of("Code") {
            Some("NoSuchBucket") => format!("{at}: there is no such bucket"),
            Some("InvalidAccessKeyId" | "SignatureDoesNotMatch") => {
                format!("{at} does not accept the key ID or the secret key")
            }
            Some("AccessDenied") => format!("{at}: this key may not do that there"),
            Some(code) => {
                let message: String = of("Message").unwrap_or_default().chars().take(300).collect();
                format!("{at} answered {code}: {message}")
            }
            None => format!("{at} answered with status {status}"),
        })
    }

    async fn text(
        &self,
        method: Method,
        url: Url,
        body: Vec<u8>,
        limit: Duration,
    ) -> Result<String, OffsiteError> {
        let res = self.send(method, url, body, limit).await?;
        res.text()
            .await
            .map_err(|e| OffsiteError::new(format!("{} broke off: {}", self.describe(), e.without_url())))
    }

    fn odd(&self) -> OffsiteError {
        OffsiteError::new(format!(
            "{} gave an answer that is not from S3 storage",
            self.describe()
        ))
    }

    pub(crate) async fn list(&self) -> Result<Vec<Copy>, OffsiteError> {
        let prefix = self.at("");
        let mut out = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut ask = ListObjectsV2::new(&self.bucket, Some(&self.credentials));
            ask.with_prefix(prefix.clone());
            ask.with_delimiter("/");
            if let Some(token) = next.take() {
                ask.with_continuation_token(token);
            }
            let said = self.text(Method::GET, ask.sign(SIGNED), Vec::new(), ASK).await?;
            let page = ListObjectsV2::parse_response(&said).map_err(|_| self.odd())?;
            out.extend(page.contents.into_iter().filter_map(|o| {
                let name = o.key.strip_prefix(&prefix)?.to_owned();
                (!name.is_empty()).then_some(Copy {
                    name,
                    bytes: o.size.unwrap_or(0),
                })
            }));
            // No bucket for backups holds more; an endless answer does.
            match page.next_continuation_token {
                Some(token) if out.len() < 100_000 => next = Some(token),
                _ => return Ok(out),
            }
        }
    }

    pub(crate) async fn put(&self, name: &str, file: &Path) -> Result<(), OffsiteError> {
        let mut from = tokio::fs::File::open(file).await?;
        let size = from.metadata().await?.len();
        let part = PART.max(size.div_ceil(MOST_PARTS));
        let object = self.at(name);
        let begin = CreateMultipartUpload::new(&self.bucket, Some(&self.credentials), &object);
        let said = self
            .text(Method::POST, begin.sign(SIGNED), Vec::new(), ASK)
            .await?;
        // Not every server names the answer as Amazon does.
        let id = inside(&said, "UploadId").ok_or_else(|| self.odd())?;
        let done = self.parts(&mut from, &object, id, part).await;
        if done.is_err() {
            // Otherwise the parts stay, unseen, and cost money.
            let stop = AbortMultipartUpload::new(&self.bucket, Some(&self.credentials), &object, id);
            let _ = self
                .send(Method::DELETE, stop.sign(SIGNED), Vec::new(), ASK)
                .await;
        }
        done
    }

    async fn parts(
        &self,
        from: &mut tokio::fs::File,
        object: &str,
        id: &str,
        size: u64,
    ) -> Result<(), OffsiteError> {
        let mut tags = Vec::new();
        for number in 1_u16.. {
            let mut body = Vec::new();
            (&mut *from).take(size).read_to_end(&mut body).await?;
            if body.is_empty() && number > 1 {
                break;
            }
            let put = UploadPart::new(&self.bucket, Some(&self.credentials), object, number, id);
            let res = self.send(Method::PUT, put.sign(SIGNED), body, CARRY).await?;
            let tag = res.headers().get(ETAG).and_then(|t| t.to_str().ok());
            tags.push(tag.ok_or_else(|| self.odd())?.to_owned());
        }
        let end = CompleteMultipartUpload::new(
            &self.bucket,
            Some(&self.credentials),
            object,
            id,
            tags.iter().map(String::as_str),
        );
        let url = end.sign(SIGNED);
        // It can answer 200 and have failed.
        let said = self
            .text(Method::POST, url, end.body().into_bytes(), CARRY)
            .await?;
        if inside(&said, "ETag").is_none() {
            return Err(self.refused(200, &said));
        }
        Ok(())
    }

    pub(crate) async fn remove(&self, name: &str) -> Result<(), OffsiteError> {
        let object = self.at(name);
        let gone = DeleteObject::new(&self.bucket, Some(&self.credentials), &object);
        self.send(Method::DELETE, gone.sign(SIGNED), Vec::new(), ASK)
            .await?;
        Ok(())
    }
}

/// The text of the first `<tag>`.
fn inside<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says_when_refused() -> Result<(), OffsiteError> {
        let s = S3::new(
            Client::new(),
            "https://s3.example.org",
            "",
            "backups",
            "/hq/",
            "id",
            "hush",
        )?;
        assert_eq!(s.describe(), "backups/hq at s3.example.org");
        assert_eq!(s.at("x"), "hq/x");
        assert!(!format!("{s:?}").contains("hush"));
        let e = s.refused(
            403,
            "<Error><Code>SignatureDoesNotMatch</Code><Message>x</Message></Error>",
        );
        assert!(
            e.to_string()
                .ends_with("does not accept the key ID or the secret key")
        );
        let e = s.refused(
            503,
            "<Error><Code>SlowDown</Code><Message>Later.</Message></Error>",
        );
        assert!(e.to_string().ends_with("answered SlowDown: Later."));
        assert!(
            s.refused(502, "<html>")
                .to_string()
                .ends_with("answered with status 502")
        );
        Ok(())
    }

    #[test]
    fn what_is_missing() {
        let s = |url, bucket, key| S3::new(Client::new(), url, "", bucket, "", key, "s");
        assert!(s("s3.example.org", "b", "k").is_err());
        assert!(s("https://s3.example.org", "", "k").is_err());
        assert!(s("https://s3.example.org", "b", "").is_err());
    }
}
