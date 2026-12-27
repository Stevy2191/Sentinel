//! Types shared by the Sentinel server and agent.
//!
//! Anything that crosses the wire between them lives here, so both sides
//! always agree on the format.

pub mod agent;

use serde::{Deserialize, Serialize};

/// Version of this build, reported by `/health` and by agents on check-in.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Overall state reported by a health check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum HealthState {
    Ok,
    Degraded,
    Down,
}

/// Body of the server's `/health` endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Health {
    pub state: HealthState,
    pub version: String,
}

impl Health {
    /// A healthy response for this build.
    pub fn ok() -> Self {
        Self {
            state: HealthState::Ok,
            version: VERSION.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_serializes_in_lowercase() -> Result<(), serde_json::Error> {
        let json = serde_json::to_string(&Health::ok())?;
        assert!(json.contains(r#""state":"ok""#), "{json}");
        let back: Health = serde_json::from_str(&json)?;
        assert_eq!(back, Health::ok());
        Ok(())
    }
}
