//! `GET /api/v2/live`: a stream (server-sent events) that names the hosts
//! that changed. It carries no data about them; the page loads what it
//! shows again, with the usual checks. Developer notes:
//! `v2/docs/dev/live-and-lists.md`.

use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::stream;
use serde::Serialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Interval;
use utoipa::ToSchema;

use super::auth::{CurrentUser, idle_seconds};
use super::{ApiError, AppState};
use crate::access::{Access, Scope};
use crate::live::{Change, Subscription};

/// Whether the person is still signed in, and what they may see, is
/// checked this often while a stream is open.
const RECHECK: Duration = Duration::from_secs(60);

/// The route.
pub fn routes() -> Router<AppState> {
    Router::new().route("/", get(live))
}

/// What a `change` event carries.
#[derive(Debug, Serialize, ToSchema)]
pub struct LiveChange {
    /// Hosts something changed on. Empty with `all`.
    pub hosts: Vec<i64>,
    /// Anything may have changed.
    pub all: bool,
}

struct Open {
    state: AppState,
    subscription: Subscription,
    recheck: Interval,
    user_id: i64,
    session_id: i64,
    scope: Scope,
}

/// Live changes, as server-sent events. One `ready` event when the stream
/// is open, then a `change` event (at most one a second) whenever a state
/// or the inventory changed on hosts you can see. Ends when you are signed
/// out.
#[utoipa::path(
    get, path = "/api/v2/live", tag = "status",
    responses(
        (status = 200, description = "A stream of `change` events", body = LiveChange, content_type = "text/event-stream"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 429, description = "Too many streams open", body = super::ErrorBody),
    )
)]
pub async fn live(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
) -> Result<Response, ApiError> {
    let user_id = session.user.id;
    let subscription = state.live.subscribe(user_id).ok_or(ApiError::RateLimited)?;
    let scope = Access::load(&state.store, user_id)
        .await
        .map_err(ApiError::internal)?
        .scope;
    let mut recheck = tokio::time::interval(RECHECK);
    recheck.reset();
    let open = Open {
        state,
        subscription,
        recheck,
        user_id,
        session_id: session.session_id,
        scope,
    };
    let ready = stream::iter([Ok::<_, Infallible>(Event::default().event("ready").data("{}"))]);
    let changes = stream::unfold(open, |mut open| async move {
        let change = open.next().await?;
        let event = Event::default().event("change").json_data(change).ok()?;
        Some((Ok(event), open))
    });
    let mut res = Sse::new(stream::StreamExt::chain(ready, changes))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
        .into_response();
    // Nginx would hold events back to fill a buffer.
    res.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(res)
}

impl Open {
    /// The next change this person may know about; `None` ends the stream.
    async fn next(&mut self) -> Option<LiveChange> {
        loop {
            let change = tokio::select! {
                _ = self.recheck.tick() => {
                    if !self.still_signed_in().await {
                        return None;
                    }
                    continue;
                }
                change = self.subscription.changes.recv() => change,
            };
            let hosts = match change {
                Ok(Change::Hosts(hosts)) => hosts,
                // Fell behind: some were missed.
                Ok(Change::All) | Err(RecvError::Lagged(_)) => {
                    return Some(LiveChange {
                        hosts: Vec::new(),
                        all: true,
                    });
                }
                Ok(Change::Closing) | Err(RecvError::Closed) => return None,
            };
            let hosts = match &self.scope {
                Scope::All => hosts.to_vec(),
                Scope::Folders { visible, .. } => {
                    let folders: Vec<i64> = visible.iter().copied().collect();
                    self.in_folders(&hosts, &folders).await?
                }
            };
            if !hosts.is_empty() {
                return Some(LiveChange { hosts, all: false });
            }
        }
    }

    async fn in_folders(&self, hosts: &[i64], folders: &[i64]) -> Option<Vec<i64>> {
        let mut conn = self.state.store.pool().acquire().await.ok()?;
        sentinel_store::status::hosts_in(&mut conn, hosts, folders)
            .await
            .ok()
    }

    async fn still_signed_in(&mut self) -> bool {
        let Ok(idle) = idle_seconds(&self.state).await else {
            return false;
        };
        let valid = self.state.store.session_is_valid(self.session_id, idle).await;
        let access = Access::load(&self.state.store, self.user_id).await;
        match (valid, access) {
            (Ok(true), Ok(access)) => {
                self.scope = access.scope;
                true
            }
            _ => false,
        }
    }
}
