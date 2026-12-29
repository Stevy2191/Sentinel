//! Media servers (later plan, L2 and L10): `/api/v2/media/test` looks at one
//! that is not a host yet, and `/api/v2/hosts/{id}/media` is for its page. Developer notes: `v2/docs/dev/media-servers.md`.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_media::Client;
use sentinel_store::{device_values, services};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use super::auth::Caller;
use super::devices::{Offer, offer};
use super::ports::seen;
use super::server_page::{self, DiskView};
use super::services::service_error;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::devices::profiles;
use crate::media::{self, KEY, Settings, checks};
use crate::services::ServiceError;

/// Looks at once, for everyone together.
static LOOKS: Semaphore = Semaphore::const_new(4);
/// No key is longer.
const LONGEST_KEY: usize = 4096;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new().route("/media/test", post(test))
}

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/media", get(of_host))
}

/// The media server of a host. Its numbers are in `/values`.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostMedia {
    /// Which one: `silo`.
    pub app: String,
    /// Its name: `Silo`.
    pub name: String,
    /// Its address.
    pub url: String,
    /// The check of whether it answers.
    pub service_id: i64,
    /// When it was read last (Unix seconds).
    pub read_at: Option<i64>,
    /// What it stores and converts on.
    pub disks: Vec<DiskView>,
}

/// The media server of a host; `null` for a host without one.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/media", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Option<HostMedia>), (status = 404, body = super::ErrorBody)))]
pub async fn of_host(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Option<HostMedia>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let all = services::for_host(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let own = all
        .into_iter()
        .find(|s| s.kind == media::ASKED.kind && media::is_answers(&s.params));
    let Some((service_id, settings)) = own.and_then(|s| Some((s.id, Settings::parse(&s.params).ok()?)))
    else {
        return Ok(Json(None));
    };
    let mut values = device_values::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    // The host may have an agent too.
    values.retain(|v| v.metric.starts_with("media_"));
    let now = jiff::Timestamp::now().as_second();
    let disks = server_page::disks(&mut conn, id, &values, STORAGE, now)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Some(HostMedia {
        app: settings.app.as_str().to_owned(),
        name: settings.app.name().to_owned(),
        url: settings.address.to_string(),
        service_id,
        read_at: values.iter().map(|v| v.at).max(),
        disks,
    })))
}

/// How full, used and size: what a media server calls them.
const STORAGE: [&str; 3] = ["media_storage_pct", "media_storage_used", "media_storage_total"];

/// Which media server to look at.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaTest {
    /// Which one it is: `silo`.
    pub app: String,
    /// Its address, `https://…`; `http://` only inside a private network.
    pub url: String,
    /// Check its certificate.
    #[serde(default = "yes")]
    pub tls_verify: bool,
    /// The key. It is used once and not kept.
    pub token: String,
}

fn yes() -> bool {
    true
}

/// What it said.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct MediaTestReply {
    /// It answered, and the key may read how it is.
    pub ok: bool,
    /// What happened, in words.
    pub message: String,
    /// Its version.
    pub version: Option<String>,
    /// The key can only read; `null` when that cannot be found out.
    pub read_only: Option<bool>,
    /// The key goes there without encryption (`http://`).
    pub in_the_open: bool,
    /// What it did not say this time.
    pub missing: Vec<String>,
    /// What can be watched, "… answers" first; empty when it does not answer.
    /// To watch one, add a service of the kind `media` with its settings.
    /// The first one also takes the key, as the secret `token`.
    pub offers: Vec<Offer>,
}

/// Looks at a media server that is not a host yet. It only reads.
#[utoipa::path(post, path = "/api/v2/media/test", tag = "devices", request_body = MediaTest,
    responses((status = 200, description = "What it said; `ok` says whether it can be read", body = MediaTestReply),
              (status = 403, body = super::ErrorBody), (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn test(
    caller: Caller,
    State(_): State<AppState>,
    ApiJson(body): ApiJson<MediaTest>,
) -> Result<Json<MediaTestReply>, ApiError> {
    // As much as adding the host would take: that asks it too.
    caller.require(Permission::InventoryEdit)?;
    let key = Zeroizing::new(body.token);
    let params = json!({
        "part": media::ANSWERS, "app": body.app, "url": body.url, "tls_verify": body.tls_verify,
    });
    let settings = Settings::parse(&params);
    let mut errors = settings.as_ref().err().cloned().unwrap_or_default();
    if key.trim().is_empty() || key.len() > LONGEST_KEY {
        errors.insert(KEY.to_owned(), "Enter the key.".to_owned());
    }
    let settings = match settings {
        Ok(settings) if errors.is_empty() => settings,
        _ => return Err(service_error(ServiceError::Invalid(errors))),
    };
    let _slot = LOOKS.try_acquire().map_err(|_| {
        ApiError::Unavailable(
            "Other media servers are being looked at. Try again in a few seconds.".to_owned(),
        )
    })?;
    let params = json!({
        "part": media::ANSWERS, "app": settings.app.as_str(),
        "url": settings.address.to_string(), "tls_verify": settings.tls_verify,
    });
    let (app, in_the_open) = (settings.app, settings.address.in_the_open());
    let server = settings.with(Zeroizing::new(key.trim().to_owned()));
    let client = Client::new().map_err(ApiError::internal)?;
    let (now, seldom, about) =
        tokio::join!(client.now(&server), client.seldom(&server), client.about(&server));
    let (mut answer, about) = match (now, about) {
        (Ok(answer), Ok(about)) => (answer, about),
        (Err(e), _) | (_, Err(e)) => {
            return Ok(Json(MediaTestReply {
                message: media::refusal(app, &e),
                in_the_open,
                ..MediaTestReply::default()
            }));
        }
    };
    answer.values.extend(seldom.values);
    answer.failed.extend(seldom.failed);
    let samples = checks::samples(&profiles::current(), app, &media::readings(&answer));
    let message = media::answers(app, &answer);
    let first = Offer {
        name: format!("{} answers", app.name()),
        params,
        recommend: "watch".to_owned(),
        now: message.clone(),
        state: "ok".to_owned(),
        value: None,
        unit: String::new(),
    };
    Ok(Json(MediaTestReply {
        ok: true,
        message,
        version: about.version,
        read_only: about.read_only,
        in_the_open,
        missing: answer.failed.iter().map(|(part, _)| (*part).to_owned()).collect(),
        offers: std::iter::once(first).chain(samples.iter().map(offer)).collect(),
    }))
}
