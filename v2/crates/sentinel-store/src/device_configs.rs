//! Copies of the configurations of network devices (migration 0171).
//! Developer notes: `v2/docs/dev/config-backup.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// How copying a device goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyRow {
    /// The host.
    pub host_id: i64,
    /// The last try (Unix seconds).
    pub tried_at: Option<i64>,
    /// The last one that worked.
    pub worked_at: Option<i64>,
    /// A shared sign-in worked before, not only somebody's own.
    pub shared_worked: bool,
    /// Why the last try failed; empty when it did not.
    pub error: String,
    /// Nights in a row without a copy.
    pub failed_nights: i32,
    /// The sign-in that worked last.
    pub credential_id: Option<i64>,
    /// Somebody wants a copy now, since when.
    pub asked_at: Option<i64>,
    /// It is being copied.
    pub running: bool,
    /// The device shows another SSH key than the one that is known.
    pub new_key: bool,
    /// The copy that somebody waits for uses this sign-in, one of their own.
    pub own_credential_id: Option<i64>,
}

/// All of them, or those of these hosts.
pub async fn copies(conn: &mut PgConnection, hosts: Option<&[i64]>) -> Result<Vec<CopyRow>, StoreError> {
    Ok(sqlx::query_as!(
        CopyRow,
        r#"SELECT c.host_id, extract(epoch FROM c.tried_at)::BIGINT AS tried_at,
                  extract(epoch FROM c.worked_at)::BIGINT AS worked_at, c.shared_worked, c.error, c.failed_nights,
                  c.credential_id, extract(epoch FROM c.asked_at)::BIGINT AS asked_at,
                  c.running_since IS NOT NULL AS "running!", k.new_kind IS NOT NULL AS "new_key!",
                  c.own_credential_id
           FROM config_copies c LEFT JOIN ssh_keys k ON k.host_id = c.host_id
           WHERE $1::BIGINT[] IS NULL OR c.host_id = ANY($1)"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The profile of every device on SNMP: what it runs.
pub async fn profiles(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, StoreError> {
    let all =
        sqlx::query!(r#"SELECT host_id, profile AS "profile!" FROM snmp_devices WHERE profile IS NOT NULL"#);
    let all = all.fetch_all(&mut *conn).await?;
    Ok(all.into_iter().map(|r| (r.host_id, r.profile)).collect())
}

/// Somebody wants a copy of these now. Those that are gone are left out, and
/// where another person waits for one with a sign-in of their own, it stays so.
pub async fn ask(conn: &mut PgConnection, hosts: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO config_copies (host_id, asked_at) SELECT id, now() FROM hosts WHERE id = ANY($1)
         ON CONFLICT (host_id) DO UPDATE SET asked_at = coalesce(config_copies.asked_at, now()),
             own_credential_id = CASE WHEN config_copies.asked_at IS NOT NULL
                                      THEN config_copies.own_credential_id END",
        hosts
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Somebody wants a copy of this one now, with a sign-in of their own.
pub async fn ask_with(conn: &mut PgConnection, host: i64, own: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO config_copies (host_id, asked_at, own_credential_id)
         SELECT id, now(), $2 FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE SET asked_at = now(), own_credential_id = $2",
        host,
        own
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A try begins, with somebody's own sign-in if it is `own`. False when the
/// host is gone, or when somebody asked for another sign-in in the meantime:
/// that must not be forgotten.
pub async fn begins(conn: &mut PgConnection, host: i64, own: Option<i64>) -> Result<bool, StoreError> {
    let begun = sqlx::query!(
        "INSERT INTO config_copies (host_id, running_since) SELECT id, now() FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE SET running_since = now(), asked_at = NULL,
             own_credential_id = NULL
         WHERE config_copies.own_credential_id IS NOT DISTINCT FROM $2",
        host,
        own
    );
    Ok(begun.execute(&mut *conn).await?.rows_affected() == 1)
}

/// The tries that were running when Sentinel stopped are done again.
pub async fn interrupted(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE config_copies SET running_since = NULL, asked_at = now() WHERE running_since IS NOT NULL"
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A try worked, with this sign-in; none when it was a person's own. That
/// one says nothing about the nights.
pub async fn worked(conn: &mut PgConnection, host: i64, credential: Option<i64>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE config_copies SET tried_at = now(), worked_at = now(), error = '',
                running_since = NULL, shared_worked = shared_worked OR $2::BIGINT IS NOT NULL,
                failed_nights = CASE WHEN $2::BIGINT IS NULL THEN failed_nights ELSE 0 END,
                credential_id = CASE WHEN $2::BIGINT IS NULL THEN credential_id
                                     ELSE (SELECT id FROM credentials WHERE id = $2) END
         WHERE host_id = $1",
        host,
        credential
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A try failed; `nightly`: that night is without a copy.
pub async fn failed(
    conn: &mut PgConnection,
    host: i64,
    error: &str,
    nightly: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE config_copies SET tried_at = now(), error = left($2, 500), running_since = NULL,
                failed_nights = failed_nights + $3 WHERE host_id = $1",
        host,
        error,
        i32::from(nightly)
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A configuration, without what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// Id.
    pub id: i64,
    /// The host.
    pub host_id: i64,
    /// When it was seen first (Unix seconds).
    pub at: i64,
    /// When it was seen last.
    pub seen_at: i64,
    /// What the device runs.
    pub system: String,
    /// Lines.
    pub lines: i32,
    /// New lines; none for the first one.
    pub added: Option<i32>,
    /// Lines that are gone.
    pub removed: Option<i32>,
    /// The parts that changed.
    pub sections: Vec<String>,
}

/// Those of a host, the newest first.
pub async fn versions(conn: &mut PgConnection, host: i64, most: i64) -> Result<Vec<Version>, StoreError> {
    Ok(sqlx::query_as!(
        Version,
        r#"SELECT id, host_id, extract(epoch FROM at)::BIGINT AS "at!",
                  extract(epoch FROM seen_at)::BIGINT AS "seen_at!", system, lines, added, removed, sections
           FROM device_configs WHERE host_id = $1 ORDER BY id DESC LIMIT $2"#,
        host,
        most
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The newest one of every host, and how many it has.
pub async fn newest(conn: &mut PgConnection) -> Result<Vec<(Version, i64)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.host_id, extract(epoch FROM c.at)::BIGINT AS "at!",
                  extract(epoch FROM c.seen_at)::BIGINT AS "seen_at!", c.system, c.lines, c.added, c.removed,
                  c.sections, n.many AS "many!"
           FROM (SELECT max(id) AS id, count(*) AS many FROM device_configs GROUP BY host_id) n
           JOIN device_configs c ON c.id = n.id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    let version = rows.into_iter().map(|r| {
        let v = Version {
            id: r.id,
            host_id: r.host_id,
            at: r.at,
            seen_at: r.seen_at,
            system: r.system,
            lines: r.lines,
            added: r.added,
            removed: r.removed,
            sections: r.sections,
        };
        (v, r.many)
    });
    Ok(version.collect())
}

/// A configuration as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// Id.
    pub id: i64,
    /// What the device runs.
    pub system: String,
    /// Packed and sealed.
    pub sealed: Vec<u8>,
}

/// One of a host's, or its newest.
pub async fn kept(conn: &mut PgConnection, host: i64, id: Option<i64>) -> Result<Option<Kept>, StoreError> {
    Ok(sqlx::query_as!(
        Kept,
        "SELECT id, system, sealed FROM device_configs
         WHERE host_id = $1 AND ($2::BIGINT IS NULL OR id = $2) ORDER BY id DESC LIMIT 1",
        host,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The one before.
pub async fn before(conn: &mut PgConnection, host: i64, id: i64) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM device_configs WHERE host_id = $1 AND id < $2 ORDER BY id DESC LIMIT 1",
        host,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The device still has it.
pub async fn seen(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE device_configs SET seen_at = now() WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A configuration to keep.
#[derive(Debug, Clone)]
pub struct NewConfig<'a> {
    /// The host.
    pub host_id: i64,
    /// What the device runs.
    pub system: &'a str,
    /// Packed and sealed.
    pub sealed: &'a [u8],
    /// Lines.
    pub lines: i32,
    /// New and gone lines; none for the first one.
    pub changed: Option<(i32, i32)>,
    /// The parts that changed.
    pub sections: &'a [String],
}

/// Keeps one.
pub async fn add(conn: &mut PgConnection, c: &NewConfig<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO device_configs (host_id, at, seen_at, system, sealed, lines, added, removed, sections)
         VALUES ($1, now(), now(), $2, $3, $4, $5, $6, $7) RETURNING id",
        c.host_id,
        c.system,
        c.sealed,
        c.lines,
        c.changed.map(|c| c.0),
        c.changed.map(|c| c.1),
        c.sections
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A change of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// The version.
    pub version: Version,
    /// The host's name.
    pub host: String,
}

/// Which changes, and in what order.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChangeFilter<'a> {
    /// Only of hosts in these folders (the user's scope).
    pub scope: Option<&'a [i64]>,
    /// Text in the host's name or the parts that changed.
    pub search: Option<&'a str>,
    /// The column to sort by, one of `CHANGE_SORTS`; without it the newest come first.
    pub sort: Option<&'a str>,
    /// From the end.
    pub desc: bool,
}

/// What changes can be sorted by.
pub const CHANGE_SORTS: &[&str] = &["at", "host", "delta"];

/// One page of the changes, and how many match.
pub async fn changes(
    conn: &mut PgConnection,
    f: &ChangeFilter<'_>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Changed>, i64), StoreError> {
    let search = crate::status::like(f.search);
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM device_configs c JOIN hosts h ON h.id = c.host_id
           WHERE c.added IS NOT NULL AND ($1::BIGINT[] IS NULL OR h.folder_id = ANY($1))
             AND ($2::TEXT IS NULL OR h.name ILIKE $2 OR array_to_string(c.sections, ' ') ILIKE $2)"#,
        f.scope,
        search
    )
    .fetch_one(&mut *conn)
    .await?;
    let rows = sqlx::query!(
        r#"SELECT c.id, c.host_id, h.name, extract(epoch FROM c.at)::BIGINT AS "at!",
                  extract(epoch FROM c.seen_at)::BIGINT AS "seen_at!", c.system, c.lines, c.added, c.removed,
                  c.sections
           FROM device_configs c JOIN hosts h ON h.id = c.host_id
           CROSS JOIN LATERAL (SELECT CASE $5::TEXT
                   WHEN 'at' THEN to_char(c.at AT TIME ZONE 'UTC', 'YYYYMMDDHH24MISS')
                   WHEN 'host' THEN lower(h.name)
                   WHEN 'delta' THEN lpad((c.added + coalesce(c.removed, 0))::TEXT, 12, '0') END AS key) o
           WHERE c.added IS NOT NULL AND ($1::BIGINT[] IS NULL OR h.folder_id = ANY($1))
             AND ($2::TEXT IS NULL OR h.name ILIKE $2 OR array_to_string(c.sections, ' ') ILIKE $2)
           ORDER BY CASE WHEN NOT $6 THEN o.key END NULLS LAST, CASE WHEN $6 THEN o.key END DESC NULLS LAST,
                    c.id DESC
           LIMIT $3 OFFSET $4"#,
        f.scope,
        search,
        limit,
        offset,
        f.sort,
        f.desc
    )
    .fetch_all(&mut *conn)
    .await?;
    let items = rows.into_iter().map(|r| Changed {
        host: r.name,
        version: Version {
            id: r.id,
            host_id: r.host_id,
            at: r.at,
            seen_at: r.seen_at,
            system: r.system,
            lines: r.lines,
            added: r.added,
            removed: r.removed,
            sections: r.sections,
        },
    });
    Ok((items.collect(), total))
}

/// Removes those that no device has had for so many days. The newest one of a
/// device always stays.
pub async fn purge(conn: &mut PgConnection, days: i32) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM device_configs c WHERE c.seen_at < now() - make_interval(days => $1)
           AND c.id < (SELECT max(n.id) FROM device_configs n WHERE n.host_id = c.host_id)",
        days
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// The checks about configurations: id, host, name, part and whether it is
/// on and has a result.
pub async fn checks(conn: &mut PgConnection) -> Result<Vec<ConfigCheck>, StoreError> {
    Ok(sqlx::query_as!(
        ConfigCheck,
        r#"SELECT s.id, s.host_id, s.name, s.params ->> 'part' AS "part!",
                  (s.state = 'enabled' AND h.state = 'enabled') AS "on!", cs.host_id IS NOT NULL AS "judged!"
           FROM services s JOIN hosts h ON h.id = s.host_id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           WHERE s.kind = 'config' AND s.params ? 'part'"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A check about a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigCheck {
    /// Service id.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// What it is about.
    pub part: String,
    /// It and its host are enabled.
    pub on: bool,
    /// It has a result.
    pub judged: bool,
}

/// A host that could be copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyHost {
    /// Id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// The folder it is in.
    pub folder_id: i64,
    /// That folder's name.
    pub folder: String,
    /// Sentinel looks after it.
    pub enabled: bool,
    /// A rule added it, and no sign-in worked yet: nobody has said that it is
    /// what it says it is, so it gets no password by itself.
    pub unmet: bool,
}

/// Every host, less those that are turned off.
pub async fn hosts(conn: &mut PgConnection) -> Result<Vec<CopyHost>, StoreError> {
    Ok(sqlx::query_as!(
        CopyHost,
        r#"SELECT h.id, h.name, h.folder_id, f.name AS folder, h.state = 'enabled' AS "enabled!",
                  (EXISTS (SELECT FROM auto_added a WHERE a.host_id = h.id)
                   AND NOT EXISTS (SELECT FROM ssh_keys k WHERE k.host_id = h.id)) AS "unmet!"
           FROM hosts h JOIN folders f ON f.id = h.folder_id
           WHERE h.state <> 'disabled' ORDER BY lower(h.name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}
