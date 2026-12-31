//! Scans, their runs, detection policies, and the devices they found
//! (migration 0140). What a scan does is in `sentinel_server::discovery`.
//! Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sqlx::PgConnection;
use sqlx::types::Json;

use crate::StoreError;

/// The unique index on names of policies.
pub const POLICY_TAKEN: &str = "detection_policies_name";
/// The unique index on names of scans.
pub const SCAN_TAKEN: &str = "scans_name";

/// What to look for, and what of that to watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Keys of what is looked for.
    pub look_for: Vec<String>,
    /// Those that get a check.
    pub watch: Vec<String>,
    /// How many scans use it.
    pub scans: i64,
}

/// All of them, by name.
pub async fn policies(conn: &mut PgConnection) -> Result<Vec<Policy>, StoreError> {
    Ok(sqlx::query_as!(
        Policy,
        r#"SELECT p.id, p.name, p.look_for, p.watch,
                  (SELECT count(*) FROM scans s WHERE s.policy_id = p.id) AS "scans!"
           FROM detection_policies p ORDER BY lower(p.name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds one (`id` is `None`) or changes one. `None` when it is gone.
pub async fn save_policy(
    conn: &mut PgConnection,
    id: Option<i64>,
    name: &str,
    look_for: &[String],
    watch: &[String],
) -> Result<Option<i64>, StoreError> {
    Ok(match id {
        None => Some(
            sqlx::query_scalar!(
                "INSERT INTO detection_policies (name, look_for, watch) VALUES ($1, $2, $3) RETURNING id",
                name,
                look_for,
                watch
            )
            .fetch_one(&mut *conn)
            .await?,
        ),
        Some(id) => {
            sqlx::query_scalar!(
                "UPDATE detection_policies SET name = $2, look_for = $3, watch = $4, updated_at = now()
                 WHERE id = $1 RETURNING id",
                id,
                name,
                look_for,
                watch
            )
            .fetch_optional(&mut *conn)
            .await?
        }
    })
}

/// Deletes one that no scan uses. `false` when one does, or it is gone.
pub async fn delete_policy(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM detection_policies p WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM scans WHERE policy_id = p.id)",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// What people choose about a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanFields {
    /// Name.
    pub name: String,
    /// `every`: each address of the ranges; `neighbors`: those that devices
    /// know.
    pub method: String,
    /// Ranges, as typed.
    pub ranges: Vec<String>,
    /// What to leave out, as typed.
    pub exclusions: Vec<String>,
    /// Credentials to try, in this order.
    pub credential_ids: Vec<i64>,
    /// Its policy.
    pub policy_id: i64,
    /// Where devices go that are in no site's networks.
    pub folder_id: Option<i64>,
    /// Packets a second.
    pub rate: i32,
    /// `daily`, `weekly` or `hours`; `None`: only by hand.
    pub repeat: Option<String>,
    /// `HH:MM`, for `daily` and `weekly`.
    pub at_time: Option<String>,
    /// 1 (Monday) to 7, for `weekly`.
    pub weekday: Option<i32>,
    /// For `hours`.
    pub every_hours: Option<i32>,
    /// Look for TLS certificates too, also those of hosts.
    pub certificates: bool,
}

/// A scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// Id.
    pub id: i64,
    /// What people chose.
    pub fields: ScanFields,
    /// When it runs next by itself (Unix seconds).
    pub next_at: Option<i64>,
}

/// All scans, or one, by name.
pub async fn scans(conn: &mut PgConnection, only: Option<i64>) -> Result<Vec<Scan>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT id, name, method, ranges, exclusions, credential_ids, policy_id, folder_id, rate, repeat,
                  to_char(at_time, 'HH24:MI') AS at_time, weekday, every_hours, certificates,
                  extract(epoch FROM next_at)::BIGINT AS next_at
           FROM scans WHERE $1::BIGINT IS NULL OR id = $1 ORDER BY lower(name)"#,
        only
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Scan {
        id: r.id,
        next_at: r.next_at,
        fields: ScanFields {
            name: r.name,
            method: r.method,
            ranges: r.ranges,
            exclusions: r.exclusions,
            credential_ids: r.credential_ids,
            policy_id: r.policy_id,
            folder_id: r.folder_id,
            rate: r.rate,
            repeat: r.repeat,
            at_time: r.at_time,
            weekday: r.weekday,
            every_hours: r.every_hours,
            certificates: r.certificates,
        },
    })
    .collect())
}

/// Adds a scan.
pub async fn insert_scan(
    conn: &mut PgConnection,
    f: &ScanFields,
    next_at: Option<i64>,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO scans (name, ranges, exclusions, credential_ids, policy_id, folder_id, rate, repeat, at_time,
                            weekday, every_hours, next_at, method, certificates)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::TEXT::TIME, $10, $11, to_timestamp($12::BIGINT), $13, $14)
         RETURNING id",
        f.name,
        &f.ranges,
        &f.exclusions,
        &f.credential_ids,
        f.policy_id,
        f.folder_id,
        f.rate,
        f.repeat,
        f.at_time,
        f.weekday,
        f.every_hours,
        next_at,
        f.method,
        f.certificates
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes a scan. A run that goes on keeps the plan it started with.
pub async fn update_scan(
    conn: &mut PgConnection,
    id: i64,
    f: &ScanFields,
    next_at: Option<i64>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE scans SET name = $2, ranges = $3, exclusions = $4, credential_ids = $5, policy_id = $6,
                folder_id = $7, rate = $8, repeat = $9, at_time = $10::TEXT::TIME, weekday = $11, every_hours = $12,
                next_at = to_timestamp($13::BIGINT), method = $14, certificates = $15, updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        &f.ranges,
        &f.exclusions,
        &f.credential_ids,
        f.policy_id,
        f.folder_id,
        f.rate,
        f.repeat,
        f.at_time,
        f.weekday,
        f.every_hours,
        next_at,
        f.method,
        f.certificates
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a scan and its runs. What it found stays.
pub async fn delete_scan(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM scans WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Sets when a scan runs next by itself.
pub async fn next(conn: &mut PgConnection, id: i64, at: Option<i64>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE scans SET next_at = to_timestamp($2::BIGINT) WHERE id = $1",
        id,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A run of a scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Id.
    pub id: i64,
    /// Its scan.
    pub scan_id: i64,
    /// `waiting`, `running`, `done`, `stopped` or `failed`.
    pub state: String,
    /// What it does, as it was at its start.
    pub plan: Value,
    /// Addresses in all.
    pub total: i32,
    /// How many are done.
    pub position: i32,
    /// Something answered at so many.
    pub answered: i32,
    /// So many of those are hosts already.
    pub known: i32,
    /// So many devices are new.
    pub found: i32,
    /// Who started it; empty for the schedule.
    pub asked_by: String,
    /// When it was asked for (Unix seconds).
    pub queued_at: i64,
    /// When it began.
    pub started_at: Option<i64>,
    /// When it ended.
    pub ended_at: Option<i64>,
    /// Why it failed.
    pub error: Option<String>,
}

/// The newest runs of a scan, or of each scan; `each` of every one.
pub async fn runs(conn: &mut PgConnection, scan: Option<i64>, each: i64) -> Result<Vec<Run>, StoreError> {
    Ok(sqlx::query_as!(
        Run,
        r#"SELECT r.id AS "id!", r.scan_id AS "scan_id!", r.state AS "state!", r.plan AS "plan!", r.total AS "total!",
                  r.position AS "position!", r.answered AS "answered!", r.known AS "known!", r.found AS "found!",
                  r.asked_by AS "asked_by!", extract(epoch FROM r.queued_at)::BIGINT AS "queued_at!",
                  extract(epoch FROM r.started_at)::BIGINT AS started_at,
                  extract(epoch FROM r.ended_at)::BIGINT AS ended_at, r.error
           FROM scans s CROSS JOIN LATERAL
                (SELECT * FROM scan_runs WHERE scan_id = s.id ORDER BY id DESC LIMIT $2) r
           WHERE $1::BIGINT IS NULL OR s.id = $1 ORDER BY r.id DESC"#,
        scan,
        each
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Asks for a run. `None` when one of this scan waits or goes on.
pub async fn queue(
    conn: &mut PgConnection,
    scan: i64,
    plan: &Value,
    total: i32,
    asked_by: &str,
    at: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO scan_runs (scan_id, plan, total, asked_by, queued_at)
         SELECT id, $2, $3, $4, to_timestamp($5::BIGINT) FROM scans WHERE id = $1
         ON CONFLICT (scan_id) WHERE ended_at IS NULL DO NOTHING RETURNING id",
        scan,
        plan,
        total,
        asked_by,
        at
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The run to go on with: one that had begun, or else the one that has
/// waited longest. It counts as running from now on.
pub async fn take_run(conn: &mut PgConnection, at: i64) -> Result<Option<Run>, StoreError> {
    Ok(sqlx::query_as!(
        Run,
        r#"UPDATE scan_runs SET state = 'running', started_at = coalesce(started_at, to_timestamp($1::BIGINT))
           WHERE id = (SELECT id FROM scan_runs WHERE ended_at IS NULL ORDER BY state = 'waiting', id LIMIT 1)
             AND ended_at IS NULL
           RETURNING id, scan_id, state, plan, total, position, answered, known, found, asked_by,
                     extract(epoch FROM queued_at)::BIGINT AS "queued_at!",
                     extract(epoch FROM started_at)::BIGINT AS started_at,
                     extract(epoch FROM ended_at)::BIGINT AS ended_at, error"#,
        at
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// What some addresses came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Something answered.
    pub answered: i32,
    /// Hosts already.
    pub known: i32,
    /// New devices.
    pub found: i32,
}

/// Notes how far a run is, of how many. `false` when it was stopped or
/// deleted.
pub async fn progress(
    conn: &mut PgConnection,
    run: i64,
    (position, total): (i32, i32),
    t: Tally,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE scan_runs SET position = least($2::INTEGER, $6::INTEGER), total = $6, answered = answered + $3,
                known = known + $4, found = found + $5
         WHERE id = $1 AND ended_at IS NULL",
        run,
        position,
        t.answered,
        t.known,
        t.found,
        total
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Lets a run begin anew, for one that cannot go on where it was.
pub async fn anew(conn: &mut PgConnection, run: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE scan_runs SET position = 0, answered = 0, known = 0, found = 0 WHERE id = $1 AND ended_at IS NULL",
        run
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The IPv4 addresses that our devices know now, and from what: `lldp`,
/// `cdp` or `arp`. One that several tell of has a row for each.
pub async fn known_nearby(conn: &mut PgConnection) -> Result<Vec<(String, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host(address) AS "address!", protocol AS "via!" FROM neighbors
           WHERE gone_at IS NULL AND family(address) = 4
           UNION SELECT host(address), 'arp' FROM arp_stays WHERE until IS NULL AND family(address) = 4"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.address, r.via))
    .collect())
}

/// Whether a run still goes on.
pub async fn goes_on(conn: &mut PgConnection, run: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM scan_runs WHERE id = $1 AND ended_at IS NULL) AS "on!""#,
        run
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Ends a run as `done` or `failed`, unless it was stopped.
pub async fn end(conn: &mut PgConnection, run: i64, error: Option<&str>, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE scan_runs SET state = CASE WHEN $2::TEXT IS NULL THEN 'done' ELSE 'failed' END, error = $2,
                ended_at = to_timestamp($3::BIGINT)
         WHERE id = $1 AND ended_at IS NULL",
        run,
        error,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Stops the run of a scan. `false` when there is none.
pub async fn stop(conn: &mut PgConnection, scan: i64, at: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE scan_runs SET state = 'stopped', ended_at = to_timestamp($2::BIGINT)
         WHERE scan_id = $1 AND ended_at IS NULL",
        scan,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Forgets runs of more than 90 days ago, and devices that nobody has seen
/// for 30 days. Ignored ones stay for a year.
pub async fn purge(conn: &mut PgConnection, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM scan_runs WHERE ended_at < to_timestamp($1::BIGINT) - INTERVAL '90 days'",
        at
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM found_devices WHERE last_seen < to_timestamp($1::BIGINT)
             - CASE WHEN ignored_at IS NULL THEN INTERVAL '30 days' ELSE INTERVAL '1 year' END",
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The addresses of hosts, each with its host: those that people gave, and
/// those that a router told are its own ports'. What a person gave goes
/// first. An address of a port counts while the port is up and no other host
/// has it: many firewalls keep the same factory address on an unused port.
pub async fn host_addresses(conn: &mut PgConnection) -> Result<BTreeMap<String, i64>, StoreError> {
    let own = sqlx::query!(
        r#"SELECT min(a.host_id) AS "id!", host(a.address) AS "address!"
           FROM interface_addresses a JOIN interfaces i ON i.id = a.interface_id
           WHERE i.gone_at IS NULL AND i.oper_status = 'up' AND NOT a.address <<= '127.0.0.0/8'
           GROUP BY host(a.address) HAVING count(DISTINCT a.host_id) = 1"#
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut all: BTreeMap<String, i64> = own.into_iter().map(|r| (r.address, r.id)).collect();
    let given = sqlx::query!(
        r#"SELECT h.id, host(a.address) AS "address!" FROM hosts h
           CROSS JOIN LATERAL unnest(h.addresses || h.address) AS a (address) WHERE a.address IS NOT NULL"#
    )
    .fetch_all(&mut *conn)
    .await?;
    all.extend(given.into_iter().map(|r| (r.address, r.id)));
    Ok(all)
}

/// The MAC address of each address, from the ARP tables of routers. Not for
/// one with many addresses: that is a router that answers for others.
pub async fn macs(
    conn: &mut PgConnection,
    addresses: &[String],
) -> Result<BTreeMap<String, String>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT ON (a.address) host(a.address) AS "address!", a.mac::TEXT AS "mac!"
           FROM arp_stays a
           WHERE a.until IS NULL AND a.address = ANY($1::TEXT[]::INET[])
             AND (SELECT count(DISTINCT o.address) FROM arp_stays o
                  WHERE o.mac = a.mac AND o.until IS NULL AND family(o.address) = 4) <= 4
           ORDER BY a.address, a.since DESC"#,
        addresses
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.address, r.mac))
    .collect())
}

/// What tells a device from others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// Where it answers.
    pub address: String,
    /// Its other addresses.
    pub addresses: BTreeSet<String>,
    /// MAC address, `aa:bb:cc:dd:ee:ff`.
    pub mac: Option<String>,
    /// Serial number.
    pub serial: Option<String>,
    /// What it calls itself over LLDP.
    pub chassis: Option<String>,
}

/// A device as a scan saw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// What tells it from others.
    pub is: Identity,
    /// Its name in DNS.
    pub dns: Option<String>,
    /// What it calls itself over NetBIOS.
    pub netbios: Option<String>,
    /// What it says of itself.
    pub facts: BTreeMap<String, String>,
    /// `device`, `network`, `ups` or `printer`.
    pub kind: String,
    /// The id of its profile, when it answers over SNMP.
    pub profile: Option<String>,
    /// The credential it accepts.
    pub credential_id: Option<i64>,
    /// Which services answer.
    pub services: Vec<String>,
    /// The checks it is to get.
    pub checks: Value,
    /// What gave it away.
    pub via: Vec<String>,
    /// Where it would go.
    pub folder_id: Option<i64>,
}

/// A device that waits for an answer, or is ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Id.
    pub id: i64,
    /// What is known of it.
    pub found: Found,
    /// The scan that saw it last.
    pub scan_id: Option<i64>,
    /// When it was seen first (Unix seconds).
    pub first_seen: i64,
    /// And last.
    pub last_seen: i64,
    /// Since when it is ignored.
    pub ignored_at: Option<i64>,
    /// Who ignored it.
    pub ignored_by: String,
    /// And why.
    pub ignored_why: String,
    /// Why a rule that matches it did not add it.
    pub not_added: Option<String>,
}

struct Raw {
    id: i64,
    address: String,
    addresses: Vec<String>,
    mac: Option<String>,
    serial: Option<String>,
    chassis: Option<String>,
    dns: Option<String>,
    netbios: Option<String>,
    facts: Json<BTreeMap<String, String>>,
    kind: String,
    profile: Option<String>,
    credential_id: Option<i64>,
    services: Vec<String>,
    checks: Value,
    via: Vec<String>,
    folder_id: Option<i64>,
    scan_id: Option<i64>,
    first_seen: i64,
    last_seen: i64,
    ignored_at: Option<i64>,
    ignored_by: String,
    ignored_why: String,
    not_added: Option<String>,
}

impl From<Raw> for Row {
    fn from(r: Raw) -> Self {
        Self {
            id: r.id,
            found: Found {
                is: Identity {
                    address: r.address,
                    addresses: r.addresses.into_iter().collect(),
                    mac: r.mac,
                    serial: r.serial,
                    chassis: r.chassis,
                },
                dns: r.dns,
                netbios: r.netbios,
                facts: r.facts.0,
                kind: r.kind,
                profile: r.profile,
                credential_id: r.credential_id,
                services: r.services,
                checks: r.checks,
                via: r.via,
                folder_id: r.folder_id,
            },
            scan_id: r.scan_id,
            first_seen: r.first_seen,
            last_seen: r.last_seen,
            ignored_at: r.ignored_at,
            ignored_by: r.ignored_by,
            ignored_why: r.ignored_why,
            not_added: r.not_added,
        }
    }
}

/// Which rows are wanted.
#[derive(Debug, Clone, Default)]
pub struct Which<'a> {
    /// Only these.
    pub ids: Option<&'a [i64]>,
    /// Only those that could be this device: they share something with it.
    pub like: Option<&'a Identity>,
    /// Only those whose address no host has by now.
    pub open: bool,
}

/// Devices that were found and are no hosts, the newest first.
pub async fn found(conn: &mut PgConnection, which: &Which<'_>) -> Result<Vec<Row>, StoreError> {
    let nobody = Identity::default();
    let like = which.like.unwrap_or(&nobody);
    let addresses: Vec<String> = like
        .addresses
        .iter()
        .chain(std::iter::once(&like.address))
        .filter(|a| !a.is_empty())
        .cloned()
        .collect();
    let rows = sqlx::query_as!(
        Raw,
        r#"SELECT f.id, host(f.address) AS "address!",
                  ARRAY(SELECT host(a) FROM unnest(f.addresses) a) AS "addresses!", f.mac::TEXT AS mac, f.serial, f.chassis,
                  f.dns, f.netbios, f.facts AS "facts: Json<BTreeMap<String, String>>", f.kind, f.profile,
                  f.credential_id, f.services, f.checks, f.via, f.folder_id, f.scan_id,
                  extract(epoch FROM f.first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM f.last_seen)::BIGINT AS "last_seen!",
                  extract(epoch FROM f.ignored_at)::BIGINT AS ignored_at, f.ignored_by, f.ignored_why, f.not_added
           FROM found_devices f
           WHERE ($1::BIGINT[] IS NULL OR f.id = ANY($1))
             AND ($2 OR f.address = ANY($3::TEXT[]::INET[]) OR f.addresses && $3::TEXT[]::INET[]
                  OR f.mac = $4::TEXT::MACADDR OR f.serial = $5 OR f.chassis = $6)
           ORDER BY f.first_seen DESC, f.address"#,
        which.ids,
        which.like.is_none(),
        &addresses,
        like.mac,
        like.serial,
        like.chassis
    )
    .fetch_all(&mut *conn)
    .await?;
    let taken = if which.open {
        host_addresses(conn).await?
    } else {
        BTreeMap::new()
    };
    let rows = rows.into_iter().map(Row::from);
    Ok(rows
        .filter(|r| !taken.contains_key(&r.found.is.address))
        .collect())
}

/// Hosts that could be this device, with what tells them from others. One
/// that is known by this DNS name alone counts as being at its address.
pub async fn hosts_like(
    conn: &mut PgConnection,
    like: &Identity,
    dns: Option<&str>,
) -> Result<Vec<(i64, Identity)>, StoreError> {
    let addresses: Vec<String> = like
        .addresses
        .iter()
        .chain(std::iter::once(&like.address))
        .cloned()
        .collect();
    Ok(sqlx::query!(
        r#"SELECT h.id AS "id!", coalesce(host(h.address), CASE WHEN lower(h.dns_name) = lower($4) THEN $5 END, '') AS "address!",
                  ARRAY(SELECT host(a) FROM unnest(h.addresses) a) AS "addresses!",
                  (SELECT v.facts ->> 'serial' FROM host_inventory v WHERE v.host_id = h.id AND v.item = 'device') AS serial,
                  d.chassis
           FROM hosts h LEFT JOIN snmp_devices d ON d.host_id = h.id
           WHERE h.address = ANY($1::TEXT[]::INET[]) OR h.addresses && $1::TEXT[]::INET[] OR d.chassis = $2
              OR (h.address IS NULL AND lower(h.dns_name) = lower($4))
              OR EXISTS (SELECT 1 FROM host_inventory v
                         WHERE v.host_id = h.id AND v.item = 'device' AND v.facts ->> 'serial' = $3)"#,
        &addresses,
        like.chassis,
        like.serial,
        dns,
        like.address
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.id,
            Identity {
                address: r.address,
                addresses: r.addresses.into_iter().collect(),
                mac: None,
                serial: r.serial,
                chassis: r.chassis,
            },
        )
    })
    .collect())
}

/// Keeps a device: as a new one, or in place of what was known of `id`.
/// Whether it is ignored does not change.
pub async fn keep(
    conn: &mut PgConnection,
    id: Option<i64>,
    f: &Found,
    scan: i64,
    at: i64,
) -> Result<i64, StoreError> {
    let addresses: Vec<String> = f.is.addresses.iter().cloned().collect();
    let facts = Json(&f.facts);
    if let Some(id) = id {
        sqlx::query!(
            "UPDATE found_devices SET address = $2::TEXT::INET, addresses = $3::TEXT[]::INET[],
                    mac = $4::TEXT::MACADDR, serial = $5, chassis = $6, dns = $7, netbios = $8, facts = $9, kind = $10,
                    profile = $11, credential_id = (SELECT id FROM credentials WHERE id = $12), services = $13,
                    checks = $14, via = $15, folder_id = (SELECT id FROM folders WHERE id = $16),
                    scan_id = (SELECT id FROM scans WHERE id = $17), last_seen = to_timestamp($18::BIGINT)
             WHERE id = $1",
            id,
            f.is.address,
            &addresses,
            f.is.mac,
            f.is.serial,
            f.is.chassis,
            f.dns,
            f.netbios,
            facts as _,
            f.kind,
            f.profile,
            f.credential_id,
            &f.services,
            f.checks,
            &f.via,
            f.folder_id,
            scan,
            at
        )
        .execute(&mut *conn)
        .await?;
        return Ok(id);
    }
    Ok(sqlx::query_scalar!(
        "INSERT INTO found_devices (address, addresses, mac, serial, chassis, dns, netbios, facts, kind, profile,
                                    credential_id, services, checks, via, folder_id, scan_id, first_seen, last_seen)
         VALUES ($1::TEXT::INET, $2::TEXT[]::INET[], $3::TEXT::MACADDR, $4, $5, $6, $7, $8, $9, $10,
                 (SELECT id FROM credentials WHERE id = $11), $12, $13, $14, (SELECT id FROM folders WHERE id = $15),
                 (SELECT id FROM scans WHERE id = $16), to_timestamp($17::BIGINT), to_timestamp($17::BIGINT))
         RETURNING id",
        f.is.address,
        &addresses,
        f.is.mac,
        f.is.serial,
        f.is.chassis,
        f.dns,
        f.netbios,
        facts as _,
        f.kind,
        f.profile,
        f.credential_id,
        &f.services,
        f.checks,
        &f.via,
        f.folder_id,
        scan,
        at
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Ignores these from now on, or (`by` is `None`) no longer. Returns those
/// that changed.
pub async fn ignore(
    conn: &mut PgConnection,
    ids: &[i64],
    by: Option<(&str, &str)>,
    at: i64,
) -> Result<Vec<i64>, StoreError> {
    let (who, why) = by.unwrap_or_default();
    Ok(sqlx::query_scalar!(
        "UPDATE found_devices SET ignored_at = CASE WHEN $2 THEN to_timestamp($5::BIGINT) END, ignored_by = $3,
                ignored_why = $4
         WHERE id = ANY($1) AND (ignored_at IS NULL) = $2 RETURNING id",
        ids,
        by.is_some(),
        who,
        why,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Forgets these: they are hosts now, the same as another, or someone took
/// them off the list.
pub async fn forget(conn: &mut PgConnection, ids: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM found_devices WHERE id = ANY($1)", ids)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The networks of each site.
pub async fn site_networks(conn: &mut PgConnection) -> Result<Vec<(i64, ipnet::IpNet)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT f.id, n.network AS "network!: ipnet::IpNet"
           FROM folders f CROSS JOIN LATERAL unnest(f.networks) AS n (network)"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.network))
    .collect())
}
