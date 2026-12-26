//! What configurations of network devices must have, or must not, and how
//! they do (migration 0171). Developer notes: `v2/docs/dev/config-backup.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// What a person says about a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleFields {
    /// Its name.
    pub name: String,
    /// All lines have to be there; if not, none may.
    pub must: bool,
    /// The lines.
    pub lines: Vec<String>,
    /// They are regular expressions.
    pub regex: bool,
    /// Which systems it is for.
    pub systems: Vec<String>,
    /// Only devices in one of these host groups; empty: all.
    pub host_groups: Vec<i64>,
    /// What a device that breaks it is: `none`, `warning` or `critical`.
    pub state: String,
    /// It counts.
    pub enabled: bool,
}

/// A rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigRule {
    /// Id.
    pub id: i64,
    /// Which edition of its lines.
    pub revision: i32,
    /// The rest.
    pub fields: RuleFields,
}

/// All of them by name, or one.
pub async fn list(conn: &mut PgConnection, only: Option<i64>) -> Result<Vec<ConfigRule>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT r.id, r.revision, r.name, r.must, r.lines, r.regex, r.systems, r.state, r.enabled,
                  ARRAY(SELECT g.host_group_id FROM config_rule_groups g WHERE g.rule_id = r.id
                        ORDER BY g.host_group_id) AS "host_groups!"
           FROM config_rules r WHERE $1::BIGINT IS NULL OR r.id = $1 ORDER BY lower(r.name)"#,
        only
    )
    .fetch_all(&mut *conn)
    .await?;
    let rule = rows.into_iter().map(|r| ConfigRule {
        id: r.id,
        revision: r.revision,
        fields: RuleFields {
            name: r.name,
            must: r.must,
            lines: r.lines,
            regex: r.regex,
            systems: r.systems,
            host_groups: r.host_groups,
            state: r.state,
            enabled: r.enabled,
        },
    });
    Ok(rule.collect())
}

/// Saves a rule: a new one, or this one. None when it is gone. Fails with a
/// unique violation when the name is taken.
pub async fn save(
    conn: &mut PgConnection,
    id: Option<i64>,
    f: &RuleFields,
) -> Result<Option<i64>, StoreError> {
    let id = match id {
        None => Some(
            sqlx::query_scalar!(
                "INSERT INTO config_rules (name, must, lines, regex, systems, state, enabled)
                 VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
                f.name,
                f.must,
                &f.lines,
                f.regex,
                &f.systems,
                f.state,
                f.enabled
            )
            .fetch_one(&mut *conn)
            .await?,
        ),
        Some(id) => {
            sqlx::query_scalar!(
            "UPDATE config_rules SET name = $2, must = $3, lines = $4, regex = $5, systems = $6, state = $7,
                        enabled = $8, updated_at = now(),
                        revision = revision + (must <> $3 OR lines <> $4 OR regex <> $5)::INT
                 WHERE id = $1 RETURNING id",
            id,
            f.name,
            f.must,
            &f.lines,
            f.regex,
            &f.systems,
            f.state,
            f.enabled
        )
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    let Some(id) = id else { return Ok(None) };
    sqlx::query!("DELETE FROM config_rule_groups WHERE rule_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO config_rule_groups (rule_id, host_group_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        &f.host_groups
    )
    .execute(&mut *conn)
    .await?;
    Ok(Some(id))
}

/// Deletes one. False when it is gone already.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let gone = sqlx::query!("DELETE FROM config_rules WHERE id = $1", id);
    Ok(gone.execute(&mut *conn).await?.rows_affected() == 1)
}

/// The rules that need a host group, by name.
pub async fn of_group(conn: &mut PgConnection, group: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT r.name FROM config_rules r JOIN config_rule_groups g ON g.rule_id = r.id
         WHERE g.host_group_id = $1 ORDER BY lower(r.name)",
        group
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts whose newest configuration was not checked against every rule
/// that is on for its system.
pub async fn unchecked(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT c.host_id
         FROM (SELECT DISTINCT ON (host_id) host_id, id, system FROM device_configs ORDER BY host_id, id DESC) c
         JOIN config_rules r ON r.enabled AND c.system = ANY(r.systems)
         LEFT JOIN config_results x ON x.host_id = c.host_id AND x.rule_id = r.id
              AND x.config_id = c.id AND x.revision = r.revision
         WHERE x.host_id IS NULL ORDER BY c.host_id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How a configuration does with a rule.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleOutcome {
    /// The host.
    pub host_id: i64,
    /// The rule.
    pub rule_id: i64,
    /// The configuration.
    pub config_id: i64,
    /// The edition of the rule.
    pub revision: i32,
    /// It meets it.
    pub ok: bool,
    /// Lines that must not be there: `[{line, text}]`.
    pub found: Value,
    /// Lines that are missing.
    pub missing: Vec<String>,
}

/// Writes one down. Nothing happens when the rule or the configuration is
/// gone by now.
pub async fn set_result(conn: &mut PgConnection, r: &RuleOutcome) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO config_results (host_id, rule_id, config_id, revision, ok, found, missing)
         SELECT c.host_id, r.id, c.id, $4, $5, $6, $7 FROM device_configs c, config_rules r
         WHERE c.id = $3 AND c.host_id = $1 AND r.id = $2
         ON CONFLICT (host_id, rule_id) DO UPDATE SET config_id = excluded.config_id,
             revision = excluded.revision, ok = excluded.ok, found = excluded.found, missing = excluded.missing",
        r.host_id,
        r.rule_id,
        r.config_id,
        r.revision,
        r.ok,
        r.found,
        &r.missing
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The results of the rules that are on, for the systems they are for now:
/// of one host, or of all.
pub async fn results(conn: &mut PgConnection, host: Option<i64>) -> Result<Vec<RuleOutcome>, StoreError> {
    Ok(sqlx::query_as!(
        RuleOutcome,
        "SELECT x.host_id, x.rule_id, x.config_id, x.revision, x.ok, x.found, x.missing
         FROM config_results x JOIN config_rules r ON r.id = x.rule_id
         JOIN device_configs c ON c.id = x.config_id
         WHERE r.enabled AND c.system = ANY(r.systems) AND ($1::BIGINT IS NULL OR x.host_id = $1)
         ORDER BY x.host_id, lower(r.name)",
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}
