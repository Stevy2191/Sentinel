//! Keeps the database's retention policies in line with the `retention.*`
//! settings (task D2; #26, #36, #43). Run at start and every hour, so a
//! changed setting takes effect within the hour. Developer notes:
//! `v2/docs/dev/metrics.md`; user-facing: `v2/help/data-retention.md`.

use sentinel_store::Store;
use sentinel_store::metrics::{self, Retained};

use crate::settings::{SettingDef, Settings, SettingsError};

/// Each retained table and the setting that says how many days it keeps.
pub const POLICIES: &[(Retained, &str)] = &[
    (Retained::Raw, "retention.metrics_raw_days"),
    (Retained::FiveMinutes, "retention.metrics_5m_days"),
    (Retained::Hour, "retention.metrics_1h_days"),
];

/// Applies the settings and removes old state changes; returns the tables whose policy changed, with
/// their new number of days.
pub async fn apply(store: &Store, settings: &Settings) -> Result<Vec<(&'static str, i32)>, SettingsError> {
    let mut changed = Vec::new();
    let mut conn = store
        .pool()
        .acquire()
        .await
        .map_err(sentinel_store::StoreError::from)?;
    for &(table, key) in POLICIES {
        let days = days(settings, key).await?;
        if metrics::set_retention(&mut conn, table, days).await? {
            changed.push((table.table(), days));
        }
    }
    let history = days(settings, STATE_HISTORY).await?;
    sentinel_store::history::purge_state_changes(&mut conn, history).await?;
    let log = days(settings, DELIVERY_LOG).await?;
    sentinel_store::alerts::purge(&mut conn, log).await?;
    sentinel_store::webhooks::purge(&mut conn, log).await?;
    sentinel_store::tickets::purge(&mut conn, log).await?;
    let configs = days(settings, DEVICE_CONFIGS).await?;
    sentinel_store::device_configs::purge(&mut conn, configs).await?;
    sentinel_store::config_versions::purge(&mut conn).await?;
    sentinel_store::pending_changes::purge(&mut conn).await?;
    sentinel_store::assistants::purge(&mut conn).await?;
    sentinel_store::device_values::purge(&mut conn).await?;
    sentinel_store::neighbors::purge(&mut conn).await?;
    sentinel_store::stations::purge(&mut conn).await?;
    sentinel_store::virt::purge(&mut conn).await?;
    sentinel_store::device_offers::purge(&mut conn).await?;
    sentinel_store::outside_routes::purge(&mut conn).await?;
    sentinel_store::tool_runs::purge(&mut conn).await?;
    sentinel_store::backups::purge(&mut conn).await?;
    Ok(changed)
}

/// How long state changes are kept; removed here, hour by hour.
const STATE_HISTORY: &str = "retention.state_history_days";

/// How long copies of device configurations are kept, from the last time a
/// device had one.
const DEVICE_CONFIGS: &str = "retention.device_configs_days";

/// How long messages stay in the delivery log, and events in the one of a
/// webhook.
const DELIVERY_LOG: &str = "retention.delivery_log_days";

async fn days(settings: &Settings, key: &'static str) -> Result<i32, SettingsError> {
    let def = SettingDef::find(key).ok_or(SettingsError::Misuse(key))?;
    settings
        .get(def)
        .await?
        .as_i64()
        .and_then(|d| i32::try_from(d).ok())
        .ok_or(SettingsError::Misuse(key))
}
