//! Hosts and services with their current state, one page at a time, for the
//! list pages. Developer notes: `v2/docs/dev/live-and-lists.md`.

use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;

/// Which rows, in what order.
#[derive(Debug, Clone, Default)]
pub struct Page<'a> {
    /// Only these folders (the user's scope); `None` is all.
    pub scope: Option<&'a [i64]>,
    /// Only this folder and everything below it.
    pub folder_id: Option<i64>,
    /// Text to find in names, addresses and labels.
    pub search: Option<&'a str>,
    /// Only these states (see [`HOST_STATES`] and [`SERVICE_STATES`]).
    pub states: Option<&'a [String]>,
    /// Only this kind: `icmp`, `http`... for services, one of `kinds` for hosts.
    pub kind: Option<&'a str>,
    /// Only this host (services: only its services).
    pub host_id: Option<i64>,
    /// Only this service (services).
    pub service_id: Option<i64>,
    /// Only these hosts (what a tag filter comes down to).
    pub hosts: Option<&'a [i64]>,
    /// What each host is (hosts); one that is left out has no kind.
    pub kinds: Option<&'a HostKinds>,
    /// `Some(false)` leaves out outside services (services: their checks),
    /// `Some(true)` everything else.
    pub outside: Option<bool>,
    /// Only hosts that run at another site than their own, or none of those
    /// (hosts).
    pub away: Option<bool>,
    /// Keep rows that belong together next to each other.
    pub group: Option<Group>,
    /// Descending.
    pub desc: bool,
    /// At most this many rows.
    pub limit: i64,
    /// Skip this many.
    pub offset: i64,
}

/// What hosts are, in words such as "Server". Tags and types decide it, which
/// SQL knows nothing of. The two lists belong together.
#[derive(Debug, Clone, Default)]
pub struct HostKinds {
    /// Host ids.
    pub hosts: Vec<i64>,
    /// The kind of each.
    pub names: Vec<String>,
}

/// What rows can be grouped by. Groups come in the list's order: with the
/// worst row first, the group it is in is first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Site.
    Site,
    /// Kind.
    Kind,
    /// Host (services).
    Host,
}

impl Group {
    /// (what makes a group, what names it).
    fn columns(self) -> (&'static str, &'static str) {
        match self {
            Self::Site => ("site_id", "site"),
            Self::Kind => ("kind", "kind"),
            Self::Host => ("host_id", "host"),
        }
    }

    /// What goes before the list's own order.
    fn order(this: Option<Self>, worst_first: bool) -> String {
        let Some((id, name)) = this.map(Self::columns) else {
            return String::new();
        };
        let worst = if worst_first {
            format!("min(rank) OVER (PARTITION BY {id}), ")
        } else {
            String::new()
        };
        format!("{worst}lower({name}) NULLS LAST, {id}, ")
    }

    fn total(this: Option<Self>) -> String {
        this.map_or_else(
            || "NULL::bigint".to_owned(),
            |g| format!("count(*) OVER (PARTITION BY {})", g.columns().0),
        )
    }
}

/// What a host's `state` can be, worst first.
pub const HOST_STATES: &[&str] = &[
    "down",
    "unreachable",
    "pending",
    "up",
    "none",
    "paused",
    "disabled",
];
/// What a service's `state` can be, worst first.
pub const SERVICE_STATES: &[&str] = &[
    "critical", "warning", "unknown", "pending", "ok", "paused", "disabled",
];

/// Columns hosts can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostSort {
    /// Worst first: the host, then its services.
    State,
    /// Name.
    Name,
    /// Address, numerically.
    Address,
    /// Site.
    Site,
    /// Kind.
    Kind,
    /// How long it has been in its state.
    Since,
}

/// Columns services can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceSort {
    /// Worst first, then the newest.
    State,
    /// Host name.
    Host,
    /// Service name.
    Name,
    /// Kind.
    Kind,
    /// How long it has been in its state.
    Since,
    /// When it was last checked.
    LastCheck,
}

/// A host with its state.
#[derive(Debug, Clone, FromRow)]
pub struct HostStatus {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Primary address.
    pub address: Option<String>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Folder.
    pub folder_id: i64,
    /// The site it is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// What it is, from [`Page::kinds`].
    pub kind: String,
    /// One of [`HOST_STATES`].
    pub state: String,
    /// The state still has to be confirmed.
    pub soft: bool,
    /// In this state since (UTC, RFC 3339).
    pub since: Option<String>,
    /// Last checked (UTC, RFC 3339).
    pub last_check: Option<String>,
    /// Last check's output.
    pub output: String,
    /// Services that are being checked.
    pub services: i64,
    /// Of those, critical.
    pub critical: i64,
    /// Warning.
    pub warning: i64,
    /// Unknown.
    pub unknown: i64,
    /// Not checked yet.
    pub pending: i64,
    /// The site it runs at, when that is not its own.
    pub runs_at_id: Option<i64>,
    /// That site's name.
    pub runs_at: Option<String>,
    /// It is the Sentinel server itself.
    pub is_sentinel: bool,
    /// It is an outside service.
    pub outside: bool,
    /// In downtime now.
    pub in_downtime: bool,
    /// People are told about its problems.
    pub alerts: bool,
    /// Labels as `key:value`.
    pub labels: Vec<String>,
    /// How many match in its group, when grouped.
    pub group_total: Option<i64>,
    total: i64,
}

/// A service with its state.
#[derive(Debug, Clone, FromRow)]
pub struct ServiceStatus {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Kind (`icmp`, `http`...).
    pub kind: String,
    /// What of the kind, for those that have parts.
    pub part: Option<String>,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The site the host is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// One of [`SERVICE_STATES`].
    pub state: String,
    /// The state still has to be confirmed.
    pub soft: bool,
    /// In this state since (UTC, RFC 3339).
    pub since: Option<String>,
    /// Last checked (UTC, RFC 3339).
    pub last_check: Option<String>,
    /// Last check's output.
    pub output: String,
    /// It or its host is in downtime now.
    pub in_downtime: bool,
    /// How many match in its group, when grouped.
    pub group_total: Option<i64>,
    total: i64,
}

// Each folder with the nearest site at or above it.
pub(crate) const PLACES: &str = "RECURSIVE places AS (
    SELECT id, NULL::bigint AS site_id, NULL::text AS site FROM folders WHERE parent_id IS NULL
    UNION ALL
    SELECT f.id, CASE WHEN f.is_site THEN f.id ELSE p.site_id END,
           CASE WHEN f.is_site THEN f.name ELSE p.site END
    FROM folders f JOIN places p ON f.parent_id = p.id
), below AS (
    SELECT id FROM folders WHERE id = $2
    UNION ALL
    SELECT f.id FROM folders f JOIN below b ON f.parent_id = b.id
)";

/// Whether host `h` is an outside service.
pub(crate) const OUTSIDE: &str = "EXISTS (SELECT 1 FROM outside_services x WHERE x.host_id = h.id)";

/// `check_status` as the pages that sum up show it: while a bad result is
/// being confirmed, `state` and `since_s` are those from before it, so that
/// these pages agree with the list of problems.
pub(crate) const CONFIRMED: &str = "(SELECT host_id, service, output,
        CASE state_type WHEN 'soft' THEN coalesce(status->>'hard_state', state) ELSE state END AS state,
        (status->>(CASE state_type WHEN 'soft' THEN 'last_hard_change' ELSE 'last_change' END))::bigint AS since_s
     FROM check_status)";

pub(crate) const TIME: &str = r#"'YYYY-MM-DD"T"HH24:MI:SS"Z"'"#;

pub(crate) fn direction(desc: bool) -> &'static str {
    if desc { "DESC" } else { "ASC" }
}

/// `%` and `_` in what people type mean themselves.
pub(crate) fn like(search: Option<&str>) -> Option<String> {
    let text = search.map(str::trim).filter(|s| !s.is_empty())?;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    Some(out)
}

/// The matching hosts of one page, and how many match in all.
pub async fn hosts(
    conn: &mut PgConnection,
    page: &Page<'_>,
    sort: HostSort,
) -> Result<(Vec<HostStatus>, i64), StoreError> {
    let dir = direction(page.desc);
    let order = match sort {
        HostSort::State => format!("rank {dir}, lower(name), id"),
        HostSort::Name => format!("lower(name) {dir}, id"),
        HostSort::Address => format!("inet {dir} NULLS LAST, lower(name), id"),
        HostSort::Site => format!("lower(site) {dir} NULLS LAST, lower(name), id"),
        HostSort::Kind => format!("lower(kind) {dir}, lower(name), id"),
        HostSort::Since => format!("since_s {dir} NULLS LAST, lower(name), id"),
    };
    // Hosts are never grouped by host.
    let group = page.group.filter(|g| *g != Group::Host);
    let order = Group::order(group, sort == HostSort::State && !page.desc) + &order;
    let group_total = Group::total(group);
    // Only fixed text goes into the statement; values are bound.
    let sql = format!(
        "WITH {PLACES}, rows AS (
            SELECT h.id, h.name, h.check_mode = 'self' AS is_sentinel, {OUTSIDE} AS outside, h.alerts, h.address AS inet, host(h.address) AS address, h.dns_name, h.folder_id,
                   p.site_id, p.site, af.id AS runs_at_id, af.name AS runs_at, coalesce(k.kind, '') AS kind,
                   CASE WHEN h.state <> 'enabled' THEN h.state
                        WHEN h.check_mode = 'none' THEN 'none'
                        ELSE lower(coalesce(cs.state, 'PENDING')) END AS state,
                   coalesce(cs.state_type = 'soft', false) AS soft,
                   CASE WHEN h.state <> 'enabled' THEN extract(epoch FROM h.state_since)::bigint
                        ELSE (cs.status->>'last_change')::bigint END AS since_s,
                   cs.last_check, coalesce(cs.output, h.state_note) AS output
            FROM hosts h
            JOIN places p ON p.id = h.folder_id
            LEFT JOIN hosts_away aw ON aw.host_id = h.id LEFT JOIN folders af ON af.id = aw.site_id
            LEFT JOIN unnest($10::bigint[], $11::text[]) k(id, kind) ON k.id = h.id
            LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
            WHERE ($1::bigint[] IS NULL OR h.folder_id = ANY($1))
              AND ($2::bigint IS NULL OR h.folder_id IN (SELECT id FROM below))
              AND ($3::text IS NULL OR h.name ILIKE $3 OR h.dns_name ILIKE $3
                   OR host(h.address) LIKE $3
                   OR EXISTS (SELECT 1 FROM unnest(h.addresses) a WHERE host(a) LIKE $3)
                   OR EXISTS (SELECT 1 FROM host_labels l
                              WHERE l.host_id = h.id AND l.key || ':' || l.value ILIKE $3)
                   OR EXISTS (SELECT 1 FROM host_custom_fields v
                              WHERE v.host_id = h.id AND v.value ILIKE $3))
              AND ($7::bigint[] IS NULL OR h.id = ANY($7))
              AND ($8::bigint IS NULL OR h.id = $8)
              AND ($9::boolean IS NULL OR {OUTSIDE} = $9)
              AND ($12::text IS NULL OR lower(k.kind) = lower($12))
              AND ($13::boolean IS NULL OR (aw.host_id IS NOT NULL) = $13)
        ), counted AS (
            SELECT rows.*, c.*,
                   CASE state WHEN 'down' THEN 0 WHEN 'unreachable' THEN 1 WHEN 'paused' THEN 8
                              WHEN 'disabled' THEN 9
                              ELSE CASE WHEN c.critical > 0 THEN 2 WHEN c.warning > 0 THEN 3
                                        WHEN c.unknown > 0 THEN 4 WHEN state = 'pending' THEN 5
                                        WHEN state = 'up' THEN 6 ELSE 7 END END AS rank
            FROM rows CROSS JOIN LATERAL (
                SELECT count(*) AS services,
                       count(*) FILTER (WHERE st.state = 'CRITICAL') AS critical,
                       count(*) FILTER (WHERE st.state = 'WARNING') AS warning,
                       count(*) FILTER (WHERE st.state = 'UNKNOWN') AS unknown,
                       count(*) FILTER (WHERE coalesce(st.state, 'PENDING') = 'PENDING') AS pending
                FROM services s
                LEFT JOIN check_status st ON st.host_id = s.host_id AND st.service = s.name
                WHERE s.host_id = rows.id AND s.state = 'enabled'
            ) c
            WHERE $4::text[] IS NULL OR rows.state = ANY($4)
        )
        SELECT id, name, address, dns_name, folder_id, site_id, site, kind, state, soft,
               to_char(to_timestamp(since_s) AT TIME ZONE 'UTC', {TIME}) AS since,
               to_char(last_check AT TIME ZONE 'UTC', {TIME}) AS last_check, output,
               services, critical, warning, unknown, pending, runs_at_id, runs_at, is_sentinel, outside,
               downtime_at(id, '', now()) IS NOT NULL AS in_downtime, alerts,
               ARRAY(SELECT l.key || ':' || l.value FROM host_labels l
                     WHERE l.host_id = counted.id ORDER BY l.key) AS labels,
               {group_total} AS group_total, count(*) OVER () AS total
        FROM counted ORDER BY {order} LIMIT $5 OFFSET $6"
    );
    let rows: Vec<HostStatus> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(page.scope)
        .bind(page.folder_id)
        .bind(like(page.search))
        .bind(page.states)
        .bind(page.limit)
        .bind(page.offset)
        .bind(page.hosts)
        .bind(page.host_id)
        .bind(page.outside)
        .bind(page.kinds.map(|k| &k.hosts))
        .bind(page.kinds.map(|k| &k.names))
        .bind(page.kind)
        .bind(page.away)
        .fetch_all(&mut *conn)
        .await?;
    let total = rows.first().map_or(0, |r| r.total);
    Ok((rows, total))
}

/// The kinds there are among the hosts `page` has in scope, by name, and how
/// many hosts each has. Only `scope`, `outside` and `kinds` count.
pub async fn host_kinds(conn: &mut PgConnection, page: &Page<'_>) -> Result<Vec<(String, i64)>, StoreError> {
    let sql = format!(
        "SELECT min(k.kind), count(*)
         FROM unnest($1::bigint[], $2::text[]) k(id, kind) JOIN hosts h ON h.id = k.id
         WHERE ($3::bigint[] IS NULL OR h.folder_id = ANY($3))
           AND ($4::boolean IS NULL OR {OUTSIDE} = $4)
         GROUP BY lower(k.kind) ORDER BY lower(k.kind)"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(page.kinds.map(|k| &k.hosts))
        .bind(page.kinds.map(|k| &k.names))
        .bind(page.scope)
        .bind(page.outside)
        .fetch_all(&mut *conn)
        .await?)
}

/// The matching services of one page, and how many match in all.
pub async fn services(
    conn: &mut PgConnection,
    page: &Page<'_>,
    sort: ServiceSort,
) -> Result<(Vec<ServiceStatus>, i64), StoreError> {
    let dir = direction(page.desc);
    let order = match sort {
        ServiceSort::State => {
            format!("rank {dir}, since_s DESC NULLS LAST, lower(host), lower(name), id")
        }
        ServiceSort::Host => format!("lower(host) {dir}, lower(name), id"),
        ServiceSort::Name => format!("lower(name) {dir}, lower(host), id"),
        ServiceSort::Kind => format!("kind {dir}, lower(host), lower(name), id"),
        ServiceSort::Since => format!("since_s {dir} NULLS LAST, id"),
        ServiceSort::LastCheck => format!("last_check {dir} NULLS LAST, id"),
    };
    let order = Group::order(page.group, sort == ServiceSort::State && !page.desc) + &order;
    let group_total = Group::total(page.group);
    let sql = format!(
        "WITH {PLACES}, rows AS (
            SELECT s.id, s.name, s.kind, s.params ->> 'part' AS part, s.host_id, h.name AS host, p.site_id, p.site,
                   CASE WHEN h.state <> 'enabled' THEN h.state
                        WHEN s.state <> 'enabled' THEN s.state
                        ELSE lower(coalesce(cs.state, 'PENDING')) END AS state,
                   coalesce(cs.state_type = 'soft', false) AS soft,
                   (cs.status->>'last_change')::bigint AS since_s,
                   cs.last_check,
                   coalesce(cs.output, nullif(s.state_note, ''), h.state_note) AS output
            FROM services s
            JOIN hosts h ON h.id = s.host_id
            JOIN places p ON p.id = h.folder_id
            LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
            WHERE ($1::bigint[] IS NULL OR h.folder_id = ANY($1))
              AND ($2::bigint IS NULL OR h.folder_id IN (SELECT id FROM below))
              AND ($3::text IS NULL OR s.name ILIKE $3 OR h.name ILIKE $3 OR host(h.address) LIKE $3)
              AND ($7::text IS NULL OR s.kind = $7)
              AND ($8::bigint IS NULL OR s.host_id = $8)
              AND ($9::bigint[] IS NULL OR s.host_id = ANY($9))
              AND ($10::bigint IS NULL OR s.id = $10)
              AND ($11::boolean IS NULL OR {OUTSIDE} = $11)
        ), ranked AS (
            SELECT rows.*, array_position(ARRAY['critical', 'warning', 'unknown', 'pending', 'ok',
                                                'paused', 'disabled'], state) AS rank
            FROM rows WHERE $4::text[] IS NULL OR state = ANY($4)
        )
        SELECT id, name, kind, part, host_id, host, site_id, site, state, soft,
               to_char(to_timestamp(since_s) AT TIME ZONE 'UTC', {TIME}) AS since,
               to_char(last_check AT TIME ZONE 'UTC', {TIME}) AS last_check, output,
               downtime_at(host_id, name, now()) IS NOT NULL AS in_downtime,
               {group_total} AS group_total, count(*) OVER () AS total
        FROM ranked ORDER BY {order} LIMIT $5 OFFSET $6"
    );
    let rows: Vec<ServiceStatus> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(page.scope)
        .bind(page.folder_id)
        .bind(like(page.search))
        .bind(page.states)
        .bind(page.limit)
        .bind(page.offset)
        .bind(page.kind)
        .bind(page.host_id)
        .bind(page.hosts)
        .bind(page.service_id)
        .bind(page.outside)
        .fetch_all(&mut *conn)
        .await?;
    let total = rows.first().map_or(0, |r| r.total);
    Ok((rows, total))
}

/// Which of these hosts are in these folders.
pub async fn hosts_in(conn: &mut PgConnection, ids: &[i64], folders: &[i64]) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM hosts WHERE id = ANY($1) AND folder_id = ANY($2)",
        ids,
        folders
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A number series of a check, for its small graph.
#[derive(Debug, Clone)]
pub struct CheckSeries {
    /// Series id.
    pub id: i64,
    /// Metric, e.g. `rtt_avg`.
    pub metric: String,
    /// Which one, when there are several.
    pub instance: String,
    /// Unit.
    pub unit: String,
}

/// The gauges of a check (`service` is empty for the host check), the ones
/// people look at first. A check read from a device has none of its own: it
/// points at values of the device with `instance`, and with `metric` at one
/// of them.
pub async fn check_series(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    limit: i64,
) -> Result<Vec<CheckSeries>, StoreError> {
    Ok(sqlx::query_as!(
        CheckSeries,
        "SELECT id, metric, instance, unit FROM series
         WHERE host_id = $1 AND kind = 'gauge'
           AND (service = $2 OR service = '@device' AND (instance, metric) IN (
                -- The check of a VPN tunnel has a word; its traffic is what there is to draw. So with others.
                SELECT v.instance, CASE WHEN (s.params ->> 'metric', v.metric) IN (
                                             ('tunnel_state', 'tunnel_in'), ('tunnel_state', 'tunnel_out'),
                                             ('sla_state', 'sla_rtt'), ('sla_state', 'sla_jitter'),
                                             ('sla_state', 'sla_loss_pct'), ('sla_state', 'sla_mos'),
                                             ('qos_dropped_pct', 'qos_offered'))
                                        THEN v.metric ELSE coalesce(s.params ->> 'metric', v.metric) END
                FROM services s JOIN series v ON v.host_id = s.host_id AND v.service = '@device'
                                             AND v.instance = coalesce(s.params ->> 'instance', s.params ->> 'path', s.params ->> 'program')
                WHERE s.host_id = $1 AND s.name = $2 AND s.kind IN ('snmp', 'agent', 'media', 'virt')
                      -- A program and a disk may have the same name.
                      AND (coalesce(s.params ->> 'part', '') NOT IN ('file', 'program', 'log')
                           OR starts_with(v.metric, s.params ->> 'part' || '_'))))
         ORDER BY array_position(ARRAY['rtt_avg', 'response_time', 'connect_time', 'days_left', 'loss', 'cpu_pct', 'memory_pct'], metric), id
         LIMIT $3",
        host_id,
        service,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The gauges of a device's port or sensor.
pub async fn device_series(
    conn: &mut PgConnection,
    host_id: i64,
    instance: &str,
) -> Result<Vec<CheckSeries>, StoreError> {
    Ok(sqlx::query_as!(
        CheckSeries,
        "SELECT id, metric, instance, unit FROM series
         WHERE host_id = $1 AND kind = 'gauge' AND service = '@device' AND instance = $2
         ORDER BY metric LIMIT 50",
        host_id,
        instance
    )
    .fetch_all(&mut *conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_wildcards_mean_themselves() {
        assert_eq!(like(Some(" sw_1% ")).as_deref(), Some("%sw\\_1\\%%"));
        assert_eq!(like(Some("  ")), None);
        assert_eq!(like(None), None);
    }
}
