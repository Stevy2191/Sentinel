//! What each person picks for themselves in "Your profile": theme, time
//! zone, start page and so on (`users.preferences`, migration 0024). Only
//! the web UI uses them. Developer notes: `v2/docs/dev/web.md`.

use sentinel_store::{Store, StoreError, folders};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

/// Dark, light, or as the person's computer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Dark (the default).
    Dark,
    /// Light.
    Light,
    /// Follow the computer.
    System,
}

/// Every preference; `null` or a missing one means the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct Preferences {
    /// Theme.
    pub theme: Option<Theme>,
    /// IANA time zone; `null` is the server's.
    pub time_zone: Option<String>,
    /// The page to open after signing in, such as `/problems`.
    pub start_page: Option<String>,
    /// Jokes in loading messages and the like (on unless `false`).
    pub fun: Option<bool>,
    /// Groups of the sidebar and of sub menus (`Tools/Services`) the person folded.
    pub closed_groups: Option<Vec<String>>,
    /// The Getting started card on the Overview (shown unless `false`).
    pub getting_started: Option<bool>,
    /// The Overview page of their own, or a shared one, that opens; `null`
    /// is Sentinel's.
    pub overview_page: Option<i64>,
}

/// Preferences to change. Leave one out to keep it; `null` goes back to
/// the default.
#[derive(Debug, Clone, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PreferencesChange {
    /// Theme.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Theme>)]
    pub theme: Option<Option<Theme>>,
    /// IANA time zone.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>)]
    pub time_zone: Option<Option<String>>,
    /// Path of the start page.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>)]
    pub start_page: Option<Option<String>>,
    /// Jokes.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<bool>)]
    pub fun: Option<Option<bool>>,
    /// Folded sidebar groups (at most 20).
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Vec<String>>)]
    pub closed_groups: Option<Option<Vec<String>>>,
    /// The Getting started card.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<bool>)]
    pub getting_started: Option<Option<bool>>,
    /// The Overview page that opens.
    #[serde(deserialize_with = "given", skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<i64>)]
    pub overview_page: Option<Option<i64>>,
}

/// Tells `null` (`Some(None)`) from a missing field (`None`).
#[allow(clippy::option_option)]
pub(crate) fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// Why preferences could not be saved.
#[derive(Debug, thiserror::Error)]
pub enum PreferencesError {
    /// A value is wrong: the field and why.
    #[error("{1}")]
    Invalid(&'static str, &'static str),
    /// Database.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Said when a start page is not [`is_page`].
pub(crate) const NOT_A_PAGE: &str = "Pick a page of Sentinel, such as /hosts.";

/// A path in the web UI: never another site, nothing odd.
pub(crate) fn is_page(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 200
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_".contains(&b))
}

impl PreferencesChange {
    fn check(&self) -> Result<(), PreferencesError> {
        if let Some(Some(page)) = &self.start_page
            && !is_page(page)
        {
            return Err(PreferencesError::Invalid("start_page", NOT_A_PAGE));
        }
        if let Some(Some(groups)) = &self.closed_groups
            && (groups.len() > 60 || groups.iter().any(|g| g.is_empty() || g.len() > 40))
        {
            return Err(PreferencesError::Invalid(
                "closed_groups",
                "At most 60 names of up to 40 characters.",
            ));
        }
        Ok(())
    }
}

impl Preferences {
    /// The user's preferences. Something stored that this version does not
    /// understand counts as "nothing picked", never as an error.
    pub async fn load(store: &Store, user_id: i64) -> Result<Self, StoreError> {
        let stored = store.preferences(user_id).await?;
        Ok(serde_json::from_value(stored).unwrap_or_default())
    }

    /// Checks and saves a change; returns all preferences.
    pub async fn change(
        store: &Store,
        user_id: i64,
        change: &PreferencesChange,
    ) -> Result<Self, PreferencesError> {
        change.check()?;
        if let Some(Some(zone)) = &change.time_zone {
            let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
            if !folders::is_time_zone(&mut conn, zone).await? {
                return Err(PreferencesError::Invalid(
                    "time_zone",
                    "Pick a time zone name such as America/Chicago.",
                ));
            }
        }
        // Only options, strings and flags: this cannot fail.
        let json = serde_json::to_value(change).unwrap_or_default();
        let all = store.change_preferences(user_id, &json).await?;
        Ok(serde_json::from_value(all).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_pages_stay_on_this_site() {
        for good in ["/", "/hosts", "/config/rules", "/help/push-checks"] {
            assert!(is_page(good), "{good}");
        }
        for bad in [
            "",
            "hosts",
            "//evil.example",
            "/\\evil.example",
            "https://evil.example",
            "/a?b",
            "/a b",
        ] {
            assert!(!is_page(bad), "{bad}");
        }
    }

    #[test]
    fn null_and_missing_differ() -> Result<(), serde_json::Error> {
        let c: PreferencesChange = serde_json::from_str(r#"{"time_zone": null, "theme": "light"}"#)?;
        assert_eq!(c.time_zone, Some(None));
        assert_eq!(c.theme, Some(Some(Theme::Light)));
        assert_eq!(c.fun, None);
        assert_eq!(
            serde_json::to_value(&c)?,
            serde_json::json!({ "time_zone": null, "theme": "light" })
        );
        Ok(())
    }
}
