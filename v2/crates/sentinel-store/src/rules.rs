//! Rules, "Thresholds and settings" (migration 0017). Rule sets, setting
//! keys and matching are in the server crate (`crate::rules`). Developer
//! notes: `v2/docs/dev/rules.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;
use crate::host_groups::Condition;

/// A rule condition as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleCondition {
    /// A folder, tag or label condition, as host groups have.
    Host(Condition),
    /// Hosts in this host group.
    HostGroup(i64),
}

/// A rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// Id.
    pub id: i64,
    /// Rule set key.
    pub rule_set: String,
    /// Order in the set, from 0.
    pub position: i32,
    /// Regular expression on the host name.
    pub host_name: Option<String>,
    /// Regular expression on the name of a check.
    pub check_name: Option<String>,
    /// Only checks of these kinds; all when empty.
    pub check_types: Vec<String>,
    /// Only for checks of ports with one of these roles.
    pub port_roles: Vec<String>,
    /// Setting key to value.
    pub settings: Value,
    /// Turned on.
    pub enabled: bool,
    /// When it stops applying (RFC 3339, UTC).
    pub expires_at: Option<String>,
    /// Past `expires_at`.
    pub expired: bool,
    /// Why the rule exists.
    pub note: String,
    /// Conditions, in the order given.
    pub conditions: Vec<RuleCondition>,
}

/// A rule's fields as written.
#[derive(Debug, Clone, Copy)]
pub struct RuleFields<'a> {
    /// Regular expression on the host name.
    pub host_name: Option<&'a str>,
    /// Regular expression on the name of a check.
    pub check_name: Option<&'a str>,
    /// Only checks of these kinds; all when empty.
    pub check_types: &'a [String],
    /// Only for checks of ports with one of these roles.
    pub port_roles: &'a [String],
    /// Setting key to value (an object).
    pub settings: &'a Value,
    /// Turned on.
    pub enabled: bool,
    /// Expiry, any form PostgreSQL reads as `timestamptz` (checked first
    /// with [`is_time`]).
    pub expires_at: Option<&'a str>,
    /// Why the rule exists.
    pub note: &'a str,
    /// Conditions.
    pub conditions: &'a [RuleCondition],
}

struct Row {
    id: i64,
    rule_set: String,
    position: i32,
    host_name: Option<String>,
    check_name: Option<String>,
    check_types: Vec<String>,
    port_roles: Vec<String>,
    settings: Value,
    enabled: bool,
    expires_at: Option<String>,
    expired: bool,
    note: String,
}

struct ConditionRow {
    rule_id: i64,
    kind: String,
    folder_id: Option<i64>,
    subfolders: bool,
    tag_group_id: Option<i64>,
    choice_id: Option<i64>,
    label_key: Option<String>,
    label_value: Option<String>,
    host_group_id: Option<i64>,
}

impl ConditionRow {
    fn condition(self) -> Option<(i64, RuleCondition)> {
        let c = match self.kind.as_str() {
            "folder" => RuleCondition::Host(Condition::Folder {
                folder_id: self.folder_id?,
                subfolders: self.subfolders,
            }),
            "tag" => RuleCondition::Host(Condition::Tag {
                group_id: self.tag_group_id?,
                choice_id: self.choice_id?,
            }),
            "label" => RuleCondition::Host(Condition::Label {
                key: self.label_key?,
                value: self.label_value,
            }),
            _ => RuleCondition::HostGroup(self.host_group_id?),
        };
        Some((self.rule_id, c))
    }
}

/// Every rule (of one set, when given), by set and position.
pub async fn list(conn: &mut PgConnection, set: Option<&str>) -> Result<Vec<Rule>, StoreError> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id, rule_set, position, host_name, check_name, check_types, port_roles, settings, enabled, note,
                  to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS expires_at,
                  (expires_at IS NOT NULL AND expires_at <= now()) AS "expired!"
           FROM rules WHERE $1::TEXT IS NULL OR rule_set = $1
           ORDER BY rule_set, position, id"#,
        set
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut conditions: Vec<(i64, RuleCondition)> = sqlx::query_as!(
        ConditionRow,
        "SELECT c.rule_id, c.kind, c.folder_id, c.subfolders, c.tag_group_id, c.choice_id,
                c.label_key, c.label_value, c.host_group_id
         FROM rule_conditions c JOIN rules r ON r.id = c.rule_id
         WHERE $1::TEXT IS NULL OR r.rule_set = $1 ORDER BY c.rule_id, c.id",
        set
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(ConditionRow::condition)
    .collect();
    Ok(rows
        .into_iter()
        .map(|r| {
            let (mine, rest): (Vec<_>, Vec<_>) = conditions.drain(..).partition(|(id, _)| *id == r.id);
            conditions = rest;
            Rule {
                id: r.id,
                rule_set: r.rule_set,
                position: r.position,
                host_name: r.host_name,
                check_name: r.check_name,
                check_types: r.check_types,
                port_roles: r.port_roles,
                settings: r.settings,
                enabled: r.enabled,
                expires_at: r.expires_at,
                expired: r.expired,
                note: r.note,
                conditions: mine.into_iter().map(|(_, c)| c).collect(),
            }
        })
        .collect())
}

/// One rule.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Rule>, StoreError> {
    let set = sqlx::query_scalar!("SELECT rule_set FROM rules WHERE id = $1", id)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(set) = set else { return Ok(None) };
    Ok(list(conn, Some(&set)).await?.into_iter().find(|r| r.id == id))
}

/// Whether PostgreSQL reads `text` as a time (`timestamptz`).
pub async fn is_time(conn: &mut PgConnection, text: &str) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT pg_input_is_valid($1, 'timestamptz') AS "ok!""#, text)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Adds a rule at the end of its set; returns its id.
pub async fn insert(conn: &mut PgConnection, set: &str, f: &RuleFields<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO rules (rule_set, position, host_name, settings, enabled, expires_at, note,
                            check_name, check_types, port_roles)
         VALUES ($1, (SELECT COALESCE(max(position) + 1, 0) FROM rules WHERE rule_set = $1),
                 $2, $3, $4, $5::TEXT::TIMESTAMPTZ, $6, $7, $8, $9)
         RETURNING id",
        set,
        f.host_name,
        f.settings,
        f.enabled,
        f.expires_at,
        f.note,
        f.check_name,
        f.check_types,
        f.port_roles
    )
    .fetch_one(&mut *conn)
    .await?;
    replace_conditions(conn, id, f.conditions).await?;
    Ok(id)
}

/// Changes a rule (not its set or position).
pub async fn update(conn: &mut PgConnection, id: i64, f: &RuleFields<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE rules SET host_name = $2, settings = $3, enabled = $4,
                expires_at = $5::TEXT::TIMESTAMPTZ, note = $6, check_name = $7, check_types = $8, port_roles = $9,
                updated_at = now()
         WHERE id = $1",
        id,
        f.host_name,
        f.settings,
        f.enabled,
        f.expires_at,
        f.note,
        f.check_name,
        f.check_types,
        f.port_roles
    )
    .execute(&mut *conn)
    .await?;
    replace_conditions(conn, id, f.conditions).await
}

async fn replace_conditions(
    conn: &mut PgConnection,
    id: i64,
    conditions: &[RuleCondition],
) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM rule_conditions WHERE rule_id = $1", id)
        .execute(&mut *conn)
        .await?;
    for c in conditions {
        let (kind, folder, subfolders, tag_group, choice, key, value, group) = match c {
            RuleCondition::Host(Condition::Folder {
                folder_id,
                subfolders,
            }) => (
                "folder",
                Some(*folder_id),
                *subfolders,
                None,
                None,
                None,
                None,
                None,
            ),
            RuleCondition::Host(Condition::Tag { group_id, choice_id }) => (
                "tag",
                None,
                true,
                Some(*group_id),
                Some(*choice_id),
                None,
                None,
                None,
            ),
            RuleCondition::Host(Condition::Label { key, value }) => (
                "label",
                None,
                true,
                None,
                None,
                Some(key.as_str()),
                value.as_deref(),
                None,
            ),
            RuleCondition::HostGroup(g) => ("host_group", None, true, None, None, None, None, Some(*g)),
        };
        sqlx::query!(
            "INSERT INTO rule_conditions (rule_id, kind, folder_id, subfolders, tag_group_id,
                                          choice_id, label_key, label_value, host_group_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            id,
            kind,
            folder,
            subfolders,
            tag_group,
            choice,
            key,
            value,
            group
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Deletes a rule and closes the gap in its set. False when there was none.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let Some(set) = sqlx::query_scalar!("DELETE FROM rules WHERE id = $1 RETURNING rule_set", id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(false);
    };
    renumber(conn, &set).await?;
    Ok(true)
}

/// Puts a set's rules in this order (`ids` must be exactly the set's rules;
/// the caller checks).
pub async fn reorder(conn: &mut PgConnection, set: &str, ids: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE rules r SET position = o.n - 1, updated_at = now()
         FROM unnest($2::BIGINT[]) WITH ORDINALITY AS o(id, n)
         WHERE r.id = o.id AND r.rule_set = $1",
        set,
        ids
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn renumber(conn: &mut PgConnection, set: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE rules r SET position = o.n
         FROM (SELECT id, row_number() OVER (ORDER BY position, id) - 1 AS n
               FROM rules WHERE rule_set = $1) o
         WHERE r.id = o.id",
        set
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// `(rule set, position)` of the rules matching on this folder (directly,
/// or as a Site choice).
pub async fn using_folder(conn: &mut PgConnection, folder: i64) -> Result<Vec<(String, i32)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT DISTINCT r.rule_set, r.position FROM rules r JOIN rule_conditions c ON c.rule_id = r.id
         JOIN tag_groups t ON t.built_in = 'site'
         WHERE c.folder_id = $1 OR (c.tag_group_id = t.id AND c.choice_id = $1)
         ORDER BY r.rule_set, r.position",
        folder
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.rule_set, r.position))
    .collect())
}

/// `(rule set, position)` of the rules matching on this tag group
/// (`choice` = `None`) or on one of its choices.
pub async fn using_tag(
    conn: &mut PgConnection,
    group: i64,
    choice: Option<i64>,
) -> Result<Vec<(String, i32)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT DISTINCT r.rule_set, r.position FROM rules r JOIN rule_conditions c ON c.rule_id = r.id
         WHERE c.tag_group_id = $1 AND ($2::BIGINT IS NULL OR c.choice_id = $2)
         ORDER BY r.rule_set, r.position",
        group,
        choice
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.rule_set, r.position))
    .collect())
}

/// `(rule set, position)` of the rules matching on this host group.
pub async fn using_host_group(conn: &mut PgConnection, group: i64) -> Result<Vec<(String, i32)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT DISTINCT r.rule_set, r.position FROM rules r JOIN rule_conditions c ON c.rule_id = r.id
         WHERE c.host_group_id = $1 ORDER BY r.rule_set, r.position",
        group
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.rule_set, r.position))
    .collect())
}

/// Serializes rule changes.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7315)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
