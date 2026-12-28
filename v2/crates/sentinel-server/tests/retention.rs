//! The retention settings reach the database's policies (task D2). Skips
//! without a test database; see `scripts/test-db.sh`.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use sentinel_server::retention;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::json;

#[tokio::test]
async fn retention_settings_are_applied() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let settings = Settings::new(db.store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    // The defaults match the migration: nothing to change.
    assert_eq!(retention::apply(&db.store, &settings).await?, vec![]);

    let def = SettingDef::find("retention.metrics_raw_days").ok_or_else(|| anyhow!("no setting"))?;
    settings
        .set(def, &json!(14), &Actor::system("test"), &Origin::default())
        .await?;
    assert_eq!(
        retention::apply(&db.store, &settings).await?,
        vec![("metrics", 14)]
    );
    assert_eq!(
        retention::apply(&db.store, &settings).await?,
        vec![],
        "applied once"
    );
    // Out of range is refused by the setting itself.
    assert!(
        settings
            .set(def, &json!(1), &Actor::system("test"), &Origin::default())
            .await
            .is_err()
    );
    Ok(())
}
