//! The background of the geographic map (D5): square pictures of another
//! server, loaded by the browser. Off until an administrator turns it on,
//! because that server then sees who looks at which place.

use serde::Serialize;
use utoipa::ToSchema;

use crate::settings::{SettingDef, Settings, SettingsError};

const OPENSTREETMAP: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

/// Where the pictures come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Tiles {
    /// The address of one, with `{z}`, `{x}` and `{y}`.
    pub url: String,
    /// Who made the map; it must be shown on it.
    pub credit: String,
    /// The page that says more.
    pub credit_url: Option<String>,
}

impl Tiles {
    /// As set; `None` when it is off.
    pub async fn load(settings: &Settings) -> Result<Option<Self>, SettingsError> {
        let text = async |key: &str| match SettingDef::find(key) {
            Some(def) => Ok::<_, SettingsError>(settings.get(def).await?.as_str().map(str::to_owned)),
            None => Ok(None),
        };
        Ok(match text("maps.tiles").await?.as_deref() {
            Some("openstreetmap") => Some(Self {
                url: OPENSTREETMAP.to_owned(),
                credit: "© OpenStreetMap contributors".to_owned(),
                credit_url: Some("https://www.openstreetmap.org/copyright".to_owned()),
            }),
            Some("own") => match text("maps.tiles_url").await?.filter(|u| is_template(u)) {
                Some(url) => Some(Self {
                    url,
                    credit: text("maps.tiles_credit").await?.unwrap_or_default(),
                    credit_url: None,
                }),
                None => None,
            },
            _ => None,
        })
    }

    /// The server, as the page's Content-Security-Policy names it.
    pub fn origin(&self) -> Option<String> {
        origin(&self.url)
    }
}

/// Whether this is the address of a map server's pictures.
pub fn is_template(url: &str) -> bool {
    origin(url).is_some_and(|o| {
        let path = url.get(o.len()..).unwrap_or_default();
        ["{z}", "{x}", "{y}"].iter().all(|p| path.contains(p))
    })
}

/// `https://name:port`. It goes into a header with rules of its own, so
/// nothing but a plain name may be in it.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "https" | "http") {
        return None;
    }
    let (server, _) = rest.split_once('/')?;
    let (name, port) = server.split_once(':').unwrap_or((server, "443"));
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    let ok = !name.is_empty() && name.chars().all(plain) && port.parse::<u16>().is_ok_and(|p| p > 0);
    ok.then(|| format!("{scheme}://{server}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_server_gets_into_the_header() {
        assert_eq!(
            origin(OPENSTREETMAP).as_deref(),
            Some("https://tile.openstreetmap.org")
        );
        assert!(is_template(OPENSTREETMAP));
        assert!(is_template(
            "http://maps.example.org:8080/tiles/{z}/{x}/{y}.png?key=1"
        ));
        for bad in [
            "https://maps.example.org/{z}/{x}.png",
            "maps.example.org/{z}/{x}/{y}.png",
            "https://{z}{x}{y}/",
            "https://*/{z}/{x}/{y}.png",
            "https://a; script-src */{z}/{x}/{y}.png",
            "https://a b/{z}/{x}/{y}.png",
            "https://a@b/{z}/{x}/{y}.png",
            "https://a:0/{z}/{x}/{y}.png",
            "data:image/png,{z}/{x}/{y}",
        ] {
            assert!(!is_template(bad), "{bad}");
        }
    }
}
