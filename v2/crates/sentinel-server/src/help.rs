//! Your own Help articles (phase 2, F4): runbooks administrators write in
//! Markdown, with pictures, and which one belongs to a problem. Private to
//! this install and part of its backups. Developer notes:
//! `v2/docs/dev/help.md`; user-facing: `v2/help/your-own-articles.md`.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::help::{self as store, Article};
use sentinel_store::{Store, StoreError, services};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::markdown::{self, Section};
use crate::rules::Evaluator;

/// The longest article, in characters.
const MAX_BODY: usize = 100_000;
/// The largest picture, in bytes.
pub const MAX_IMAGE: usize = 5 * 1_024 * 1_024;
/// All pictures together: they are in every backup.
const MAX_IMAGES: i64 = 200 * 1_024 * 1_024;

/// Why nothing was done.
#[derive(Debug, thiserror::Error)]
pub enum HelpError {
    /// It does not exist.
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// Something uses it.
    #[error("It is the runbook of {0}. Choose another one there first.")]
    InUse(String),
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for HelpError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn invalid(field: &str, why: &str) -> HelpError {
    HelpError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

/// An article to save.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ArticleInput {
    /// Title, 1 to 120 characters.
    pub title: String,
    /// Markdown, at most 100,000 characters.
    pub body: String,
}

/// An article as the Help pages show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArticleView {
    /// Its address: `/help/<slug>`.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Safe HTML.
    pub html: String,
    /// Its parts, for search and the list of headings.
    pub sections: Vec<Section>,
    /// Other articles it links to.
    pub links: Vec<String>,
    /// When it changed last (RFC 3339).
    pub updated_at: String,
    /// Who changed it.
    pub updated_by: String,
}

/// An article to edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArticleSource {
    /// Title.
    pub title: String,
    /// Markdown.
    pub body: String,
}

/// An article, named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Runbook {
    /// Its address: `/help/<slug>`.
    pub slug: String,
    /// Title.
    pub title: String,
}

/// The runbook of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ServiceRunbook {
    /// The one that counts.
    pub runbook: Option<Runbook>,
    /// It is the service's own, not the one its host has.
    pub own: bool,
}

fn view(a: Article) -> ArticleView {
    let shown = markdown::article(&a.title, &a.body);
    ArticleView {
        slug: a.slug,
        title: a.title,
        html: shown.html,
        sections: shown.sections,
        links: shown.links,
        updated_at: crate::ingest::rfc3339(a.updated_at),
        updated_by: a.updated_by,
    }
}

/// Every article of your own, by title.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<ArticleView>, HelpError> {
    Ok(store::articles(conn).await?.into_iter().map(view).collect())
}

/// One article's Markdown.
pub async fn source(conn: &mut PgConnection, slug: &str) -> Result<ArticleSource, HelpError> {
    let a = store::article(conn, slug, false)
        .await?
        .ok_or(HelpError::NotFound("The article"))?;
    Ok(ArticleSource {
        title: a.title,
        body: a.body,
    })
}

fn check(input: &ArticleInput) -> Result<(String, String), HelpError> {
    let mut e = BTreeMap::new();
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control) {
        e.insert("title".to_owned(), "Use 1 to 120 characters.".to_owned());
    }
    let body = input.body.replace("\r\n", "\n");
    if body.trim().is_empty() {
        e.insert("body".to_owned(), "Write something.".to_owned());
    } else if body.chars().count() > MAX_BODY || body.contains('\0') {
        e.insert("body".to_owned(), "Keep it under 100,000 characters.".to_owned());
    }
    if e.is_empty() {
        Ok((title.to_owned(), body))
    } else {
        Err(HelpError::Invalid(e))
    }
}

/// `our-call-the-fiber-provider` for "Call the fiber provider". Pure.
fn slug_of(title: &str, n: usize) -> String {
    let words: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let mut slug = "our".to_owned();
    for w in words.split_whitespace() {
        // Room for a number at the end.
        if slug.len() + w.len() > 70 {
            break;
        }
        slug.push('-');
        slug.push_str(w);
    }
    if slug == "our" {
        slug.push_str("-article");
    }
    if n > 1 {
        slug += &format!("-{n}");
    }
    slug
}

/// Adds an article (`slug` is `None`) or changes one.
pub async fn save(
    store_: &Store,
    slug: Option<&str>,
    input: &ArticleInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<ArticleView, HelpError> {
    let (title, body) = check(input)?;
    let mut tx = store_.pool().begin().await?;
    let before = match slug {
        Some(s) => Some(
            store::article(&mut tx, s, true)
                .await?
                .ok_or(HelpError::NotFound("The article"))?,
        ),
        None => None,
    };
    if store::title_taken(&mut tx, &title, slug.unwrap_or_default()).await? {
        return Err(invalid("title", "Another article has this title."));
    }
    let slug = match &before {
        Some(b) => {
            store::update(&mut tx, &b.slug, &title, &body, &actor.name).await?;
            b.slug.clone()
        }
        None => {
            let mut n = 1;
            loop {
                let slug = slug_of(&title, n);
                if store::add(&mut tx, &slug, &title, &body, &actor.name).await? {
                    break slug;
                }
                n += 1;
                if n > 100 {
                    return Err(invalid("title", "Use another title."));
                }
            }
        }
    };
    let side = |title: &str, body: &str| json!({"name": title, "text": body});
    let after = side(&title, &body);
    let before = before.map(|b| side(&b.title, &b.body));
    if before.as_ref() != Some(&after) {
        record(&mut tx, actor, origin, &slug, before, Some(after)).await?;
    }
    store::sweep_images(&mut tx).await?;
    let saved = store::article(&mut tx, &slug, false)
        .await?
        .ok_or(HelpError::NotFound("The article"))?;
    tx.commit().await?;
    Ok(view(saved))
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    slug: &str,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), StoreError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "help_article",
            object_id: slug,
            action: match (&before, &after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

/// Deletes an article nothing uses as its runbook.
pub async fn delete(store_: &Store, slug: &str, actor: &Actor, origin: &Origin) -> Result<(), HelpError> {
    let mut tx = store_.pool().begin().await?;
    let a = store::article(&mut tx, slug, true)
        .await?
        .ok_or(HelpError::NotFound("The article"))?;
    let uses = store::uses(&mut tx, slug).await?;
    if !uses.is_empty() {
        return Err(HelpError::InUse(uses.join(", ")));
    }
    store::delete(&mut tx, slug).await?;
    let before = json!({"name": a.title, "text": a.body});
    record(&mut tx, actor, origin, slug, Some(before), None).await?;
    store::sweep_images(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// What kind of picture this is, by its first bytes. No SVG: those can run
/// scripts. Pure.
fn image_kind(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Keeps a picture for an article; returns its address.
pub async fn add_image(conn: &mut PgConnection, base64: &str) -> Result<String, HelpError> {
    let data = B64
        .decode(base64)
        .map_err(|_| invalid("data", "The picture did not arrive whole."))?;
    if data.len() > MAX_IMAGE {
        return Err(invalid("data", "Use a picture under 5 MB."));
    }
    let kind = image_kind(&data).ok_or_else(|| invalid("data", "Use a PNG, JPEG, GIF or WebP picture."))?;
    if store::image_bytes(conn).await? > MAX_IMAGES {
        return Err(invalid(
            "data",
            "The articles have 200 MB of pictures already. Delete some first.",
        ));
    }
    let id = store::add_image(conn, kind, &data).await?;
    Ok(format!("{}{id}", markdown::IMAGES))
}

async fn named(conn: &mut PgConnection, slug: Option<String>) -> Result<Option<Runbook>, StoreError> {
    let Some(slug) = slug.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    Ok(store::title(conn, &slug)
        .await?
        .map(|title| Runbook { slug, title }))
}

/// The runbook for a host, or for one of its services: the service's own,
/// else what the host, a rule or a folder says.
pub async fn runbook(
    conn: &mut PgConnection,
    host: i64,
    service: Option<i64>,
) -> Result<ServiceRunbook, StoreError> {
    if let Some(id) = service {
        let slug = store::service_runbook(conn, id).await?;
        let own = named(conn, slug).await?;
        if own.is_some() {
            return Ok(ServiceRunbook {
                runbook: own,
                own: true,
            });
        }
    }
    let value = Evaluator::load(conn).await?.value(host, "help.runbook");
    let slug = value.and_then(|v| v.as_str().map(str::to_owned));
    Ok(ServiceRunbook {
        runbook: named(conn, slug).await?,
        own: false,
    })
}

/// Gives a service a runbook of its own; `None`: its host's counts.
pub async fn set_service_runbook(
    store_: &Store,
    service: i64,
    slug: Option<&str>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), HelpError> {
    let mut tx = store_.pool().begin().await?;
    let row = services::get(&mut tx, service, true)
        .await?
        .ok_or(HelpError::NotFound("The service"))?;
    if let Some(s) = slug
        && store::title(&mut tx, s).await?.is_none()
    {
        return Err(invalid("runbook", "There is no such article in the Help wiki."));
    }
    let before = store::service_runbook(&mut tx, service).await?;
    if before.as_deref() != slug {
        store::set_service_runbook(&mut tx, service, slug).await?;
        let side = |s: Option<&str>| Some(json!({"name": row.name, "runbook": s}));
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "service",
                object_id: &service.to_string(),
                action: ChangeAction::Update,
                before: side(before.as_deref()),
                after: side(slug),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_come_from_titles() {
        assert_eq!(
            slug_of("Call the fiber provider!", 1),
            "our-call-the-fiber-provider"
        );
        assert_eq!(slug_of("  Überlauf / Wasser ", 3), "our-berlauf-wasser-3");
        assert_eq!(slug_of("???", 1), "our-article");
        assert!(slug_of(&"word ".repeat(40), 99).len() <= 80);
    }

    #[test]
    fn pictures_are_what_they_say() {
        assert_eq!(image_kind(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_kind(b"RIFF1234WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_kind(b"<svg xmlns=\"\">"), None);
        assert_eq!(image_kind(b""), None);
    }
}
