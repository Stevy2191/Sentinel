//! Database tests for the settings service: env seeding, secret settings
//! and the secret-key fingerprint check. They skip without a test database
//! (see `scripts/test-db.sh`).

use std::sync::Arc;

use anyhow::Result;
use secrecy::ExposeSecret;
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings, SettingsError};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::json;

fn admin() -> Actor {
    Actor::user(1, "admin")
}

fn ring() -> Arc<KeyRing> {
    Arc::new(KeyRing::new(SecretKey::generate().expect("rng")))
}

fn def(key: &str) -> &'static SettingDef {
    SettingDef::find(key).expect("registered")
}

fn config(extra: &[(&str, &str)]) -> Config {
    let mut vars = vec![(
        "SENTINEL_DATABASE_URL".to_owned(),
        "postgres://u:p@db/sentinel".to_owned(),
    )];
    vars.extend(extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    Config::from_vars(vars).expect("valid config")
}

#[tokio::test]
async fn env_seeds_once_then_the_stored_value_wins() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let settings = Settings::new(db.store.clone(), ring());
    let url = def("general.external_url");
    assert_eq!(settings.get(url).await?, json!(null));
    assert_eq!(settings.get(def("smtp.port")).await?, json!(587), "default");

    let first = config(&[("SENTINEL_EXTERNAL_URL", "https://one.example.org")]);
    assert_eq!(
        settings.apply_seeds(&first.seeds).await?,
        vec!["general.external_url"]
    );
    assert_eq!(settings.get(url).await?, json!("https://one.example.org"));

    // An admin changes it; a restart with the old (or a new) env keeps it.
    settings
        .set(
            url,
            &json!("https://admin.example.org/"),
            &admin(),
            &Origin::default(),
        )
        .await?;
    let second = config(&[("SENTINEL_EXTERNAL_URL", "https://two.example.org")]);
    assert!(settings.apply_seeds(&second.seeds).await?.is_empty());
    assert_eq!(settings.get(url).await?, json!("https://admin.example.org"));

    // Reset goes back to the default; the next start seeds again.
    settings.reset(url, &admin(), &Origin::default()).await?;
    assert_eq!(settings.get(url).await?, json!(null));
    assert_eq!(
        settings.apply_seeds(&second.seeds).await?,
        vec!["general.external_url"]
    );

    let err = settings
        .set(url, &json!("not a url"), &admin(), &Origin::default())
        .await
        .expect_err("invalid");
    assert!(matches!(err, SettingsError::Invalid { .. }), "{err}");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn secret_settings_are_sealed_in_the_database() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let settings = Settings::new(db.store.clone(), ring());
    let pw = def("smtp.password");
    assert!(!settings.is_secret_set(pw).await?);

    let cfg = config(&[("SENTINEL_SMTP_PASSWORD", "hunter2-from-env")]);
    settings.apply_seeds(&cfg.seeds).await?;
    assert!(settings.is_secret_set(pw).await?);
    assert_eq!(
        settings
            .get_secret(pw)
            .await?
            .map(|s| s.expose_secret().to_owned())
            .as_deref(),
        Some("hunter2-from-env")
    );

    settings
        .set_secret(pw, "hunter2-changed", &admin(), &Origin::default())
        .await?;
    let raw = db
        .store
        .setting("smtp.password")
        .await?
        .expect("stored")
        .to_string();
    assert!(!raw.contains("hunter2"), "plaintext in the database: {raw}");
    assert!(raw.contains("sealed"), "{raw}");
    assert_eq!(
        settings
            .get_secret(pw)
            .await?
            .map(|s| s.expose_secret().to_owned())
            .as_deref(),
        Some("hunter2-changed")
    );

    // Plain and secret settings cannot be mixed up.
    assert!(matches!(settings.get(pw).await, Err(SettingsError::Misuse(_))));
    assert!(matches!(
        settings
            .set_secret(def("smtp.host"), "x", &admin(), &Origin::default())
            .await,
        Err(SettingsError::Misuse(_))
    ));

    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_different_key_is_refused_at_startup() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let first = Settings::new(db.store.clone(), ring());
    first.check_key().await?;
    first.check_key().await?; // same key again: fine

    let other = Settings::new(db.store.clone(), ring());
    let err = other.check_key().await.expect_err("wrong key");
    assert!(matches!(err, SettingsError::WrongKey { .. }), "{err}");
    assert!(err.to_string().contains("Restore the key file"), "{err}");
    let refused: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'secrets.key_mismatch' AND outcome = 'denied'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(refused, 1, "a refused key is audited");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn every_settings_write_is_in_the_history_and_audit_log() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let settings = Settings::new(db.store.clone(), ring());
    settings.check_key().await?;
    let cfg = config(&[
        ("SENTINEL_EXTERNAL_URL", "https://one.example.org"),
        ("SENTINEL_SMTP_PASSWORD", "hunter2-env"),
    ]);
    settings.apply_seeds(&cfg.seeds).await?;
    let origin = Origin {
        ip: Some("10.20.0.9".parse()?),
        request_id: Some("req-settings-1".to_owned()),
    };
    let url = def("general.external_url");
    settings
        .set(url, &json!("https://two.example.org"), &admin(), &origin)
        .await?;
    settings
        .set(url, &json!("https://two.example.org"), &admin(), &origin)
        .await?; // no change
    settings
        .set_secret(def("smtp.password"), "hunter2-new", &admin(), &origin)
        .await?;
    settings.reset(url, &admin(), &origin).await?;
    settings.reset(url, &admin(), &origin).await?; // already gone

    let rows: Vec<(String, String, String, serde_json::Value)> =
        sqlx::query_as("SELECT actor_name, object_id, action, diff FROM config_changes ORDER BY id")
            .fetch_all(db.store.pool())
            .await?;
    let summary: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|(a, o, c, _)| (a.as_str(), o.as_str(), c.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("env", "general.external_url", "create"),
            ("env", "smtp.password", "create"),
            ("admin", "general.external_url", "update"),
            ("admin", "smtp.password", "update"),
            ("admin", "general.external_url", "delete"),
        ]
    );
    assert_eq!(
        rows[2].3,
        json!([{"path": "value", "before": "https://one.example.org", "after": "https://two.example.org"}])
    );
    assert_eq!(
        rows[3].3,
        json!([{"path": "value.sealed", "before": "[redacted]", "after": "[redacted]"}]),
        "a secret change is visible without its value"
    );
    let all: String = sqlx::query_scalar(
        "SELECT string_agg(before::text || after::text || diff::text, ' ') FROM config_changes",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert!(!all.contains("hunter2"), "{all}");

    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log ORDER BY chain_seq")
        .fetch_all(db.store.pool())
        .await?;
    assert_eq!(
        actions,
        vec![
            "secrets.key_registered",
            "setting.create",
            "setting.create",
            "setting.update",
            "setting.update",
            "setting.delete",
        ]
    );
    let ip: Option<String> =
        sqlx::query_scalar("SELECT host(source_ip) FROM audit_log WHERE action = 'setting.delete'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(ip.as_deref(), Some("10.20.0.9"));
    assert_eq!(db.store.verify_audit_chain().await?, None);
    Ok(db.drop_db().await?)
}
