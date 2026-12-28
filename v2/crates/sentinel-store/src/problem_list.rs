//! Problems across hosts, one page at a time, for the Problems page.
//! Developer notes: `v2/docs/dev/problems.md`.

use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;
use crate::status::{PLACES, TIME, direction, like};

/// Severities, worst first.
pub const SEVERITIES: &[&str] = &["disaster", "high", "average", "warning", "information"];

/// Which problems, in what order.
#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    /// Only these folders (the user's scope); `None` is all.
    pub scope: Option<&'a [i64]>,
    /// Only this folder and everything below it.
    pub folder_id: Option<i64>,
    /// Text to find in the host, service, trigger, output and ticket.
    pub search: Option<&'a str>,
    /// Open ones, closed ones, or both.
    pub open: Option<bool>,
    /// With `open`: also closed ones that need a fix note.
    pub or_needs_fix: bool,
    /// Only these severities.
    pub severities: Option<&'a [String]>,
    /// Only on these hosts (tags, host groups, one host).
    pub hosts: Option<&'a [i64]>,
    /// Only about this service.
    pub service_id: Option<i64>,
    /// Only acknowledged ones, or only those nobody has.
    pub acked: Option<bool>,
    /// Only those nobody is told about for now, or without them.
    pub suppressed: Option<bool>,
    /// Only those in downtime (closed ones: that opened in one), or only the
    /// others.
    pub in_downtime: Option<bool>,
    /// Only symptoms of other problems, or without them.
    pub symptoms: Option<bool>,
    /// Only those open at some time in the last this many hours.
    pub hours: Option<i32>,
    /// Only this one.
    pub id: Option<i64>,
    /// Hosts whose problems are somebody else's: outside services, unless it
    /// looks like this side.
    pub elsewhere: &'a [i64],
    /// Only the problems on those, or without them.
    pub outside: Option<bool>,
    /// Those come after all others, whatever the order.
    pub own_first: bool,
}

/// Columns problems can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Open before closed, worst first, then the newest.
    Severity,
    /// When it started.
    Opened,
    /// Host.
    Host,
    /// How long it has lasted.
    Duration,
    /// When it ended; open ones last.
    Closed,
}

/// A problem in a list.
#[derive(Debug, Clone, FromRow)]
pub struct Row {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// It is on one of `Filter::elsewhere`.
    pub outside: bool,
    /// The host is gone; this is what it was called.
    pub host_deleted: bool,
    /// The site the host is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// Service name; `""` for the host itself.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// Trigger name; `""` for the check's own state.
    pub trigger: String,
    /// The trigger's id, if it still exists.
    pub trigger_id: Option<i64>,
    /// Its trigger lets people close it.
    pub manual_close: bool,
    /// The check's state now (`critical`), for an open problem of a check.
    pub state: Option<String>,
    /// Severity as shown.
    pub severity: String,
    /// The check's own, when a person set another.
    pub check_severity: Option<String>,
    /// What the check says.
    pub output: String,
    /// Started (UTC, RFC 3339).
    pub opened_at: String,
    /// Ended.
    pub closed_at: Option<String>,
    /// Why it ended.
    pub close_note: String,
    /// Who closed it by hand.
    pub closed_by: Option<String>,
    /// How long it has lasted (seconds).
    pub seconds: i64,
    /// Times raised while open.
    pub times_fired: i32,
    /// How often this happened in the last 7 days, with this one.
    pub fired_7d: i64,
    /// Acknowledged.
    pub acked_at: Option<String>,
    /// By.
    pub acked_by: Option<String>,
    /// Until it closes, not only until the state changes.
    pub ack_sticky: bool,
    /// No further escalation while acknowledged.
    pub ack_stops_escalation: bool,
    /// From the start to the acknowledgement (seconds).
    pub ack_seconds: Option<i64>,
    /// Nobody is told until then, when that is still to come.
    pub suppressed_until: Option<String>,
    /// The downtime its host or service is in now, for an open one.
    pub downtime_id: Option<i64>,
    /// Until when.
    pub downtime_until: Option<String>,
    /// The problem that causes this one.
    pub root_id: Option<i64>,
    /// That one's host.
    pub root_host_id: Option<i64>,
    /// The host's name.
    pub root_host: Option<String>,
    /// Open problems this one causes.
    pub symptoms: i64,
    /// Hosts that cannot be reached because of it.
    pub hosts_cut_off: i64,
    /// It opened in downtime.
    pub opened_in_downtime: bool,
    /// Ticket at the service desk.
    pub ticket: Option<String>,
    /// Its address.
    pub ticket_url: Option<String>,
    /// It is over, and its ticket waits for someone to say what fixed it.
    pub needs_fix: bool,
    /// What fixed it: the newest comment that says so.
    pub fix: Option<String>,
    /// Comments people left.
    pub comments: i64,
}

/// The newest problem of a ticket that waits, once it is over and until
/// someone wrote down a fix, also when the desk has not heard of that yet.
macro_rules! needs_fix {
    () => {
        "(p.closed_at IS NOT NULL AND p.id = ANY(ARRAY(
            SELECT max(l.problem_id) FROM tickets w JOIN ticket_problems l ON l.ticket_id = w.id
            WHERE w.waits AND w.state IN ('open', 'on_hold')
            GROUP BY w.id
            HAVING NOT EXISTS (
                SELECT 1 FROM ticket_problems n JOIN problem_events e ON e.problem_id = n.problem_id
                WHERE n.ticket_id = w.id AND e.kind = 'comment' AND e.detail -> 'fixed' = 'true'))))"
    };
}

// $1 scope, $2 folder, $3 text, $4 open, $5 hosts, $6 service, $7 acked,
// $8 suppressed, $9 hours, $10 id,
// $11 in downtime, $12 symptoms, $13 or needs a fix note, $14 hosts of
// somebody else, $15 only on those.
const WHERE: &str = concat!(
    "($1::bigint[] IS NULL OR h.folder_id = ANY($1))
      AND ($2::bigint IS NULL OR h.folder_id IN (SELECT id FROM below))
      AND ($3::text IS NULL OR h.name ILIKE $3 OR p.service ILIKE $3 OR p.trigger ILIKE $3
           OR p.output ILIKE $3 OR p.ticket ILIKE $3)
      AND ($4::bool IS NULL OR (p.closed_at IS NULL) = $4
           OR ($13 AND ",
    needs_fix!(),
    "))
      AND ($5::bigint[] IS NULL OR p.host_id = ANY($5))
      AND ($6::bigint IS NULL OR s.id = $6)
      AND ($7::bool IS NULL OR (p.acked_at IS NOT NULL) = $7)
      AND ($8::bool IS NULL OR coalesce(p.suppressed_until > now(), false) = $8)
      AND ($9::int IS NULL OR p.closed_at IS NULL OR p.closed_at > now() - make_interval(hours => $9))
      AND ($10::bigint IS NULL OR p.id = $10)
      AND ($11::bool IS NULL OR (CASE WHEN p.closed_at IS NULL
                                      THEN downtime_at(p.host_id, p.service, now())
                                      ELSE p.downtime_id END IS NOT NULL) = $11)
      AND ($12::bool IS NULL OR (p.root_id IS NOT NULL) = $12)
      AND ($15::bool IS NULL OR (p.host_id = ANY($14)) = $15)"
);

const FROM: &str = "problems p
     JOIN problem_hosts h ON h.id = p.host_id
     JOIN places pl ON pl.id = h.folder_id
     LEFT JOIN services s ON s.host_id = p.host_id AND s.name = p.service";

const RANK: &str =
    "array_position(ARRAY['disaster', 'high', 'average', 'warning', 'information'], p.shown_severity)";

macro_rules! bound {
    ($query:expr, $f:expr) => {
        $query
            .bind($f.scope)
            .bind($f.folder_id)
            .bind(like($f.search))
            .bind($f.open)
            .bind($f.hosts)
            .bind($f.service_id)
            .bind($f.acked)
            .bind($f.suppressed)
            .bind($f.hours)
            .bind($f.id)
            .bind($f.in_downtime)
            .bind($f.symptoms)
            .bind($f.or_needs_fix)
            .bind($f.elsewhere)
            .bind($f.outside)
    };
}

/// One page of the matching problems.
pub async fn page(
    conn: &mut PgConnection,
    f: &Filter<'_>,
    sort: Sort,
    desc: bool,
    limit: i64,
    offset: i64,
) -> Result<Vec<Row>, StoreError> {
    let dir = direction(desc);
    let seconds = "extract(epoch FROM coalesce(p.closed_at, now()) - p.opened_at)";
    let order = match sort {
        Sort::Severity => format!("(p.closed_at IS NOT NULL), {RANK} {dir}, p.opened_at DESC, p.id DESC"),
        Sort::Opened => format!("p.opened_at {dir}, p.id {dir}"),
        Sort::Host => format!("lower(h.name) {dir}, p.service, p.opened_at DESC, p.id DESC"),
        Sort::Duration => format!("{seconds} {dir}, p.id DESC"),
        Sort::Closed => format!("p.closed_at {dir} NULLS LAST, p.id {dir}"),
    };
    let order = if f.own_first {
        format!("p.host_id = ANY($14), {order}")
    } else {
        order
    };
    let needs_fix = needs_fix!();
    // Only fixed text goes into the statement; values are bound. The page is
    // cut first, so the counts per row are made for its rows only.
    let sql = format!(
        "WITH {PLACES}, page AS (
            SELECT row_number() OVER (ORDER BY {order}) AS n, p.id, p.host_id, h.name AS host, h.deleted AS host_deleted,
                   pl.site_id, pl.site, s.id AS service_id, greatest({seconds}, 0)::bigint AS seconds
            FROM {FROM} WHERE {WHERE} AND ($16::text[] IS NULL OR p.shown_severity = ANY($16))
            ORDER BY {order} LIMIT $17 OFFSET $18
        )
        SELECT page.id, page.host_id, page.host, page.host_id = ANY($14) AS outside, page.host_deleted, page.site_id, page.site, page.service_id, page.seconds,
               p.service, p.trigger, t.id AS trigger_id, coalesce(t.manual_close, false) AS manual_close,
               CASE WHEN p.closed_at IS NULL AND p.trigger = '' THEN lower(cs.state) END AS state,
               p.shown_severity AS severity, CASE WHEN p.own_severity <> p.severity THEN p.severity END AS check_severity,
               p.output, to_char(p.opened_at AT TIME ZONE 'UTC', {TIME}) AS opened_at,
               to_char(p.closed_at AT TIME ZONE 'UTC', {TIME}) AS closed_at, p.close_note, p.closed_by,
               p.times_fired,
               (SELECT count(*) FROM problems o WHERE o.host_id = p.host_id AND o.service = p.service
                  AND o.trigger = p.trigger
                  AND (o.id = p.id OR o.opened_at > now() - INTERVAL '7 days')) AS fired_7d,
               to_char(p.acked_at AT TIME ZONE 'UTC', {TIME}) AS acked_at, p.acked_by, p.ack_sticky,
               p.ack_stops_escalation, greatest(extract(epoch FROM p.acked_at - p.opened_at), 0)::bigint AS ack_seconds,
               CASE WHEN p.suppressed_until > now()
                    THEN to_char(p.suppressed_until AT TIME ZONE 'UTC', {TIME}) END AS suppressed_until,
               dt.id AS downtime_id, to_char(dt.ends_at AT TIME ZONE 'UTC', {TIME}) AS downtime_until,
               p.root_id, rh.id AS root_host_id, rh.name AS root_host,
               (SELECT count(*) FROM problems y WHERE y.root_id = p.id AND y.closed_at IS NULL) AS symptoms,
               CASE WHEN p.closed_at IS NULL AND p.service = '' AND p.trigger = ''
                    THEN (SELECT count(*) FROM hosts_cut_off_by(p.host_id)) ELSE 0 END AS hosts_cut_off,
               p.downtime_id IS NOT NULL AS opened_in_downtime, p.ticket, p.ticket_url,
               {needs_fix} AS needs_fix,
               (SELECT e.text FROM problem_events e WHERE e.problem_id = p.id AND e.kind = 'comment'
                  AND e.detail -> 'fixed' = 'true' ORDER BY e.id DESC LIMIT 1) AS fix,
               (SELECT count(*) FROM problem_events e WHERE e.problem_id = p.id AND e.kind = 'comment') AS comments
        FROM page JOIN problems p ON p.id = page.id
        LEFT JOIN triggers t ON p.trigger <> '' AND t.host_id = p.host_id AND t.name = p.trigger
        LEFT JOIN check_status cs ON cs.host_id = p.host_id AND cs.service = p.service
        LEFT JOIN problems r ON r.id = p.root_id LEFT JOIN problem_hosts rh ON rh.id = r.host_id
        LEFT JOIN downtimes dt ON p.closed_at IS NULL AND dt.id = downtime_at(p.host_id, p.service, now())
        ORDER BY page.n"
    );
    Ok(bound!(sqlx::query_as(AssertSqlSafe(sql)), f)
        .bind(f.severities)
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *conn)
        .await?)
}

/// How many match per severity, and whether they are somebody else's; the severity filter itself is left out, so
/// a page can show what choosing another would give.
pub async fn counts(conn: &mut PgConnection, f: &Filter<'_>) -> Result<Vec<(String, bool, i64)>, StoreError> {
    let sql = format!(
        "WITH {PLACES} SELECT p.shown_severity, p.host_id = ANY($14), count(*) FROM {FROM} WHERE {WHERE} GROUP BY 1, 2"
    );
    Ok(bound!(sqlx::query_as(AssertSqlSafe(sql)), f)
        .fetch_all(&mut *conn)
        .await?)
}
