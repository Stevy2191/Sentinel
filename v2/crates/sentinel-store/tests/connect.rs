//! A database password with characters a URL would need escaped works
//! when it is given on its own (`DbConfig::password`, set from
//! `SENTINEL_DATABASE_PASSWORD`). Needs `SENTINEL_TEST_DATABASE_URL`.

use std::str::FromStr;
use std::time::Duration;

use anyhow::Result;
use sentinel_store::testing::TestDb;
use sentinel_store::{DbConfig, Store};
use sqlx::postgres::PgConnectOptions;

#[tokio::test]
async fn a_password_with_url_characters_works_on_its_own() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    let base = PgConnectOptions::from_str(&std::env::var("SENTINEL_TEST_DATABASE_URL")?)?;
    let role = format!("sentinel_pw_{}", std::process::id());
    let password = "a/b@c:d#e%f?g&h=i+j k'l";
    // Role names and passwords cannot be bound; both are ours. The quote in
    // the password is doubled for the SQL literal.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r#"CREATE ROLE "{role}" LOGIN PASSWORD '{}'"#,
        password.replace('\'', "''")
    )))
    .execute(db.store.pool())
    .await?;

    let url = format!(
        "postgres://{role}@{}:{}/sentinel",
        base.get_host(),
        base.get_port()
    );
    let mut config = DbConfig::new(url);
    config.wait = Duration::ZERO;

    config.password = Some(password.to_owned());
    let store = Store::connect(&config).await?;
    let one: i32 = sqlx::query_scalar("SELECT 1").fetch_one(store.pool()).await?;
    assert_eq!(one, 1);
    store.pool().close().await;

    // The wrong password is refused, so the right one really was checked.
    config.password = Some("wrong".to_owned());
    assert!(Store::connect(&config).await.is_err());

    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(r#"DROP ROLE "{role}""#)))
        .execute(db.store.pool())
        .await?;
    Ok(db.drop_db().await?)
}
