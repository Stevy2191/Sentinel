//! `GET /install.sh`: the installer of the agent for Linux, with this
//! server's address in it (phase 5, C1). The packages it downloads are files
//! beside the web interface (`/agent/...`), which the image brings along.

use axum::Extension;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::api::AppState;
use crate::api::security::ClientInfo;
use crate::settings::{SettingDef, SettingsError};

const SCRIPT: &str = include_str!("../../../sentinel-agent/package/install.sh");

/// The script. Without a sign-in: it holds nothing secret.
pub async fn script(State(state): State<AppState>, client: Option<Extension<ClientInfo>>) -> Response {
    let address = match address(&state, client.as_ref().map(|Extension(c)| c)).await {
        Ok(address) => address,
        Err(e) => {
            tracing::error!(error = %e, "the address of this server could not be read");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let script = SCRIPT.replace("@SERVER@", &address.unwrap_or_default());
    (
        [
            (header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        script,
    )
        .into_response()
}

/// Where servers reach Sentinel: the address in the settings, or else the one
/// that this request used.
pub async fn address(state: &AppState, client: Option<&ClientInfo>) -> Result<Option<String>, SettingsError> {
    let mut set = None;
    if let Some(def) = SettingDef::find("general.external_url") {
        set = state.settings.get(def).await?.as_str().and_then(plain);
    }
    Ok(set.or_else(|| client.and_then(asked_for)))
}

/// The address that the one who asks has used.
fn asked_for(client: &ClientInfo) -> Option<String> {
    let scheme = if client.https { "https" } else { "http" };
    plain(&format!("{scheme}://{}", client.host.as_deref()?))
}

/// An address that is only that. It comes from outside and goes into a script
/// that root runs, so nothing passes that a shell could read otherwise.
fn plain(address: &str) -> Option<String> {
    let address = address.trim_end_matches('/');
    let safe = |c: char| c.is_ascii_alphanumeric() || "-._~:/[]".contains(c);
    (!address.is_empty() && address.chars().all(safe)).then(|| address.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_goes_into_the_script() {
        let asked = |host: &str, https| {
            asked_for(&ClientInfo {
                ip: None,
                https,
                host: Some(host.to_owned()),
            })
        };
        let there = Some("https://sentinel.example.org".to_owned());
        assert_eq!(asked("sentinel.example.org", true), there);
        assert_eq!(asked("[::1]:3101", false).as_deref(), Some("http://[::1]:3101"));
        assert_eq!(plain("https://sentinel.example.org/"), there);
        for wrong in [
            "a'; reboot; '",
            "a b",
            "$(reboot)",
            "a`b`",
            "a\nb",
            "a\"b",
            "a\\b",
        ] {
            assert_eq!(asked(wrong, true), None, "{wrong}");
        }
        assert_eq!(SCRIPT.matches("@SERVER@").count(), 1);
    }
}
