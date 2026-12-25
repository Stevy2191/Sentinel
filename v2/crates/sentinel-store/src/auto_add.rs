//! Rules that add found devices by themselves, and what they added
//! (migration 0142). How they work is in `sentinel_server::discovery::auto`.
//! Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::{BTreeSet, HashMap};

use sqlx::PgConnection;

use crate::StoreError;

/// The unique index on names of rules.
pub const RULE_TAKEN: &str = "auto_add_rules_name";

/// What people choose about a rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleFields {
    /// Name.
    pub name: String,
    /// Whether it adds anything.
    pub enabled: bool,
    /// Ranges the address must be in, as typed; empty: any.
    pub ranges: Vec<String>,
    /// Part of the maker's name; empty: any.
    pub maker: String,
    /// What its name looks like, with `*` for anything; empty: any.
    pub name_like: String,
    /// Where it goes; `None`: where the inbox proposes it.
    pub folder_id: Option<i64>,
    /// At most so many in 24 hours.
    pub daily_limit: i32,
    /// Who gets an email about it.
    pub tell_user_id: Option<i64>,
}

/// A rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Id.
    pub id: i64,
    /// What people chose.
    pub fields: RuleFields,
}

/// All rules, by name. A device goes by the first that matches.
pub async fn rules(conn: &mut PgConnection) -> Result<Vec<Rule>, StoreError> {
    Ok(sqlx::query!(
        "SELECT id, name, enabled, ranges, maker, name_like, folder_id, daily_limit, tell_user_id
         FROM auto_add_rules ORDER BY lower(name)"
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Rule {
        id: r.id,
        fields: RuleFields {
            name: r.name,
            enabled: r.enabled,
            ranges: r.ranges,
            maker: r.maker,
            name_like: r.name_like,
            folder_id: r.folder_id,
            daily_limit: r.daily_limit,
            tell_user_id: r.tell_user_id,
        },
    })
    .collect())
}

/// Adds a rule (`id` is `None`) or changes one.
pub async fn save(conn: &mut PgConnection, id: Option<i64>, f: &RuleFields) -> Result<i64, StoreError> {
    if let Some(id) = id {
        sqlx::query!(
            "UPDATE auto_add_rules SET name = $2, enabled = $3, ranges = $4, maker = $5, name_like = $6,
                    folder_id = $7, daily_limit = $8, tell_user_id = $9, updated_at = now()
             WHERE id = $1",
            id,
            f.name,
            f.enabled,
            &f.ranges,
            f.maker,
            f.name_like,
            f.folder_id,
            f.daily_limit,
            f.tell_user_id
        )
        .execute(&mut *conn)
        .await?;
        return Ok(id);
    }
    Ok(sqlx::query_scalar!(
        "INSERT INTO auto_add_rules (name, enabled, ranges, maker, name_like, folder_id, daily_limit, tell_user_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        f.name,
        f.enabled,
        &f.ranges,
        f.maker,
        f.name_like,
        f.folder_id,
        f.daily_limit,
        f.tell_user_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Deletes a rule. What it added stays.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM auto_add_rules WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// How many hosts each rule added since `since` (Unix seconds).
pub async fn counts(conn: &mut PgConnection, since: i64) -> Result<HashMap<i64, i64>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT rule_id AS "rule!", count(*) AS "n!" FROM auto_added
           WHERE rule_id IS NOT NULL AND added_at > to_timestamp($1::BIGINT) GROUP BY rule_id"#,
        since
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.rule, r.n))
    .collect())
}

/// A host that a rule added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// The rule's name at the time.
    pub rule: String,
    /// The host; `None` when someone deleted it.
    pub host_id: Option<i64>,
    /// Its name now, or as it was added.
    pub host: String,
    /// Where it was found.
    pub address: String,
    /// When (Unix seconds).
    pub at: i64,
}

/// What rules added since `since`, the newest first.
pub async fn added(conn: &mut PgConnection, since: i64, most: i64) -> Result<Vec<Added>, StoreError> {
    Ok(sqlx::query_as!(
        Added,
        r#"SELECT a.rule_name AS rule, a.host_id, coalesce(h.name, a.host_name) AS "host!",
                  host(a.address) AS "address!", extract(epoch FROM a.added_at)::BIGINT AS "at!"
           FROM auto_added a LEFT JOIN hosts h ON h.id = a.host_id
           WHERE a.added_at > to_timestamp($1::BIGINT) ORDER BY a.added_at DESC, a.id DESC LIMIT $2"#,
        since,
        most
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Notes that a rule added a host.
pub async fn note(
    conn: &mut PgConnection,
    rule: &Rule,
    (host_id, host): (i64, &str),
    address: &str,
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO auto_added (rule_id, rule_name, host_id, host_name, address, added_at)
         VALUES ((SELECT id FROM auto_add_rules WHERE id = $1), $2, $3, $4, $5::TEXT::INET, to_timestamp($6::BIGINT))",
        rule.id,
        rule.fields.name,
        host_id,
        host,
        address,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The addresses of hosts that rules added and someone deleted.
pub async fn unwanted(conn: &mut PgConnection) -> Result<BTreeSet<String>, StoreError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT DISTINCT host(address) AS "a!" FROM auto_added WHERE host_id IS NULL"#)
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .collect(),
    )
}

/// Says beside a found device why it was not added, or takes that back.
pub async fn not_added(conn: &mut PgConnection, found: i64, why: Option<&str>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE found_devices SET not_added = left($2, 500) WHERE id = $1 AND not_added IS DISTINCT FROM left($2, 500)",
        found,
        why
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets what was added more than a year ago.
pub async fn purge(conn: &mut PgConnection, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM auto_added WHERE added_at < to_timestamp($1::BIGINT) - INTERVAL '1 year'",
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
