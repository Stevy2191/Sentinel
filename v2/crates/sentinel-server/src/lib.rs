//! Sentinel 2 central server. Phase 0 holds only the skeleton: routing and a
//! health endpoint, so CI, packaging and the UI kit have something to run.

use axum::{Json, Router, routing::get};
use sentinel_core::Health;

pub mod config;
pub mod secrets;
pub mod settings;

/// Builds the HTTP router.
pub fn router() -> Router {
    Router::new().route("/health", get(health))
}

async fn health() -> Json<Health> {
    Json(Health::ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use sentinel_core::HealthState;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_reports_ok() -> anyhow::Result<()> {
        let res = router()
            .oneshot(Request::get("/health").body(Body::empty())?)
            .await?;
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.into_body().collect().await?.to_bytes();
        let health: Health = serde_json::from_slice(&body)?;
        assert_eq!(health.state, HealthState::Ok);
        Ok(())
    }
}
