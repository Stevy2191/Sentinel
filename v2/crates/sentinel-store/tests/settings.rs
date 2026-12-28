//! Database tests for the settings queries (see tests/migrations.rs for how
//! database tests run).

use anyhow::Result;
use sentinel_store::testing::TestDb;
use serde_json::json;

#[tokio::test]
async fn seed_stores_only_the_first_value_and_set_replaces() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let s = &db.store;
    assert_eq!(s.setting("general.external_url").await?, None);

    assert!(
        s.seed_setting("general.external_url", &json!("https://a.example.org"), "env")
            .await?
    );
    assert!(
        !s.seed_setting("general.external_url", &json!("https://b.example.org"), "env")
            .await?
    );
    assert_eq!(
        s.setting("general.external_url").await?,
        Some(json!("https://a.example.org"))
    );

    s.set_setting("general.external_url", &json!("https://c.example.org"), "admin")
        .await?;
    assert!(
        !s.seed_setting("general.external_url", &json!("https://d.example.org"), "env")
            .await?
    );
    assert_eq!(
        s.setting("general.external_url").await?,
        Some(json!("https://c.example.org"))
    );

    assert!(s.clear_setting("general.external_url").await?);
    assert_eq!(s.setting("general.external_url").await?, None);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn malformed_keys_are_refused_by_the_database() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    for bad in ["", "Upper.case", "trailing.", "space key", "1starts.with_digit"] {
        assert!(
            db.store.set_setting(bad, &json!(1), "test").await.is_err(),
            "{bad:?}"
        );
    }
    Ok(db.drop_db().await?)
}
