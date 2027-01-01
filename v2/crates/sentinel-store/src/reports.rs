//! Reports (migration 0290): what people put together, the reports made from
//! it, follow-ups and emails; and the facts reports are made of. What a report
//! says is up to the server. Developer notes: `v2/docs/dev/reports.md`.

use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;
use crate::status::{OUTSIDE, PLACES};
use crate::uptime::TELLS_UP;

/// The unique index on the names of saved reports.
pub const NAME_TAKEN: &str = "report_setups_name";

/// Which problems a report counts. Symptoms of others never do.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counted<'a> {
    /// Only in these folders.
    pub scope: Option<&'a [i64]>,
    /// Only on these hosts.
    pub hosts: Option<&'a [i64]>,
    /// Only these.
    pub ids: Option<&'a [i64]>,
    /// Only these severities.
    pub severities: Option<&'a [String]>,
    /// Those that were open at some time from here (Unix seconds)
    pub from: i64,
    /// to here.
    pub to: i64,
    /// Also those of outside services.
    pub outside: bool,
    /// Also those that began in planned downtime.
    pub downtime: bool,
}

/// A problem as reports see it.
#[derive(Debug, Clone, Default, PartialEq, Eq, FromRow)]
pub struct Incident {
    /// Its id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The host's folder.
    pub folder_id: i64,
    /// Its site.
    pub site: Option<String>,
    /// Service; `""` for the host itself.
    pub service: String,
    /// Trigger; `""` for the check's own state.
    pub trigger: String,
    /// What the check says.
    pub output: String,
    /// Severity as shown.
    pub severity: String,
    /// Began (Unix seconds).
    pub from: i64,
    /// Ended; `None` while it goes on.
    pub to: Option<i64>,
    /// Acknowledged.
    pub acked_at: Option<i64>,
    /// By.
    pub acked_by: Option<String>,
    /// Something was down, not only slow or nearly full.
    pub down: bool,
    /// Ticket.
    pub ticket: Option<String>,
    /// What a person says it came from.
    pub cause: Option<String>,
    /// What fixed it, as somebody wrote.
    pub fix: Option<String>,
    /// How its service is checked; `""` for the host itself, or when the
    /// service is gone.
    pub kind: String,
    /// The value its service looks at, when it is one of a device's.
    pub metric: String,
}

/// The problems that count, the oldest first (at most 20,000).
pub async fn incidents(conn: &mut PgConnection, c: &Counted<'_>) -> Result<Vec<Incident>, StoreError> {
    // Only fixed text goes into the statement; values are bound.
    let sql = format!(
        "WITH {PLACES}
         SELECT p.id, p.host_id, h.name AS host, h.folder_id, pl.site, p.service, p.trigger, p.output,
                p.shown_severity AS severity, extract(epoch FROM p.opened_at)::BIGINT AS \"from\",
                extract(epoch FROM p.closed_at)::BIGINT AS \"to\", extract(epoch FROM p.acked_at)::BIGINT AS acked_at,
                p.acked_by, p.ticket, c.cause,
                p.trigger = '' AND (p.service = '' OR p.output LIKE 'The port is down%' OR EXISTS (
                    SELECT 1 FROM services s WHERE s.host_id = p.host_id AND s.name = p.service AND s.kind IN {TELLS_UP})) AS down,
                (SELECT e.text FROM problem_events e WHERE e.problem_id = p.id AND e.kind = 'comment'
                   AND e.detail -> 'fixed' = 'true' ORDER BY e.id DESC LIMIT 1) AS fix,
                coalesce(sv.kind, '') AS kind, coalesce(sv.params ->> 'metric', '') AS metric
         FROM problems p JOIN problem_hosts h ON h.id = p.host_id JOIN places pl ON pl.id = h.folder_id
         LEFT JOIN problem_causes c ON c.problem_id = p.id
         LEFT JOIN services sv ON sv.host_id = p.host_id AND sv.name = p.service
         WHERE ($1::bigint[] IS NULL OR h.folder_id = ANY($1)) AND ($3::bigint[] IS NULL OR p.host_id = ANY($3))
           AND ($4::bigint[] IS NULL OR p.id = ANY($4)) AND ($5::text[] IS NULL OR p.shown_severity = ANY($5))
           AND p.opened_at < to_timestamp($6::BIGINT) AND (p.closed_at IS NULL OR p.closed_at > to_timestamp($7::BIGINT))
           AND ($8 OR NOT {OUTSIDE}) AND ($9 OR p.downtime_id IS NULL)
           AND ($4::bigint[] IS NOT NULL OR p.root_id IS NULL)
         ORDER BY p.opened_at, p.id LIMIT 20000"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(c.scope)
        .bind(None::<i64>)
        .bind(c.hosts)
        .bind(c.ids)
        .bind(c.severities)
        .bind(c.to)
        .bind(c.from)
        .bind(c.outside)
        .bind(c.downtime)
        .fetch_all(&mut *conn)
        .await?)
}

/// A host that could not be reached, or had trouble, because of a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutOff {
    /// The problem behind it.
    pub problem_id: i64,
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
}

/// Every host that these problems cut off. As far as the history of states
/// goes back: those behind them that were unreachable meanwhile, and those
/// with problems of their own because of them.
pub async fn cut_off(conn: &mut PgConnection, problems: &[i64]) -> Result<Vec<CutOff>, StoreError> {
    Ok(sqlx::query_as!(
        CutOff,
        r#"WITH RECURSIVE behind AS (
               SELECT p.id AS problem_id, w.host_id FROM problems p JOIN parents_now w ON w.parent_id = p.host_id
               WHERE p.id = ANY($1) AND p.service = '' AND p.trigger = ''
               UNION
               SELECT b.problem_id, w.host_id FROM behind b JOIN parents_now w ON w.parent_id = b.host_id
           ), cut AS (
               SELECT b.problem_id, b.host_id FROM behind b JOIN problems p ON p.id = b.problem_id
               WHERE EXISTS (SELECT 1 FROM state_changes c
                             WHERE c.host_id = b.host_id AND c.service = '' AND c.state = 'UNREACHABLE'
                               -- It can be noticed before the problem itself is certain.
                               AND c.at > p.opened_at - INTERVAL '10 minutes'
                               AND (p.closed_at IS NULL OR c.at < p.closed_at))
               UNION
               SELECT y.root_id, y.host_id FROM problems y WHERE y.root_id = ANY($1) AND y.service = '' AND y.trigger = ''
           )
           SELECT cut.problem_id AS "problem_id!", h.id AS "host_id!", h.name AS "host!", h.folder_id AS "folder_id!"
           FROM cut JOIN problems p ON p.id = cut.problem_id JOIN problem_hosts h ON h.id = cut.host_id
           WHERE h.id <> p.host_id
           ORDER BY cut.problem_id, lower(h.name), h.id LIMIT 20000"#,
        problems
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The site of every host, by name; those without one are left out.
pub async fn sites_of(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    let sql = format!(
        "WITH {PLACES} SELECT h.id, pl.site FROM problem_hosts h JOIN places pl ON pl.id = h.folder_id
         WHERE h.id = ANY($1) AND pl.site IS NOT NULL"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(hosts)
        .bind(None::<i64>)
        .fetch_all(&mut *conn)
        .await?)
}

/// The problems that these came from, without those among them.
pub async fn roots(conn: &mut PgConnection, problems: &[i64]) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT root_id AS "root_id!" FROM problems
           WHERE id = ANY($1) AND root_id IS NOT NULL AND root_id <> ALL($1)"#,
        problems
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether these hosts answered all the time between two moments (Unix
/// seconds). Hosts that are not checked themselves are left out, and all of
/// them when the history of states does not go back that far.
pub async fn online(
    conn: &mut PgConnection,
    hosts: &[i64],
    from: i64,
    to: i64,
) -> Result<Vec<(i64, bool)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT h.id, NOT (
                  EXISTS (SELECT 1 FROM state_changes c WHERE c.host_id = h.id AND c.service = '' AND c.state_type = 'hard'
                            AND c.state IN ('DOWN', 'UNREACHABLE')
                            AND c.at BETWEEN to_timestamp($2::BIGINT) AND to_timestamp($3::BIGINT))
                  OR coalesce((SELECT c.state IN ('DOWN', 'UNREACHABLE') FROM state_changes c
                               WHERE c.host_id = h.id AND c.service = '' AND c.at < to_timestamp($2::BIGINT)
                               ORDER BY c.id DESC LIMIT 1), false)) AS "online!"
           FROM hosts h
           WHERE h.id = ANY($1) AND h.check_mode <> 'none'
             AND EXISTS (SELECT 1 FROM state_changes c WHERE c.at < to_timestamp($2::BIGINT))"#,
        hosts,
        from,
        to
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.online)).collect())
}

/// When a device last started (Unix seconds), as far as it says so.
pub async fn started(conn: &mut PgConnection, host: i64) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT extract(epoch FROM coalesce(restarted_at, booted_at))::BIGINT AS at
           FROM snmp_devices WHERE host_id = $1"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// A planned downtime.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Planned {
    /// Began (Unix seconds).
    pub from: i64,
    /// Ended, or will.
    pub to: i64,
    /// Why.
    pub reason: String,
    /// Who planned it.
    pub author: String,
    /// What it was for.
    pub targets: String,
}

/// Downtimes between two moments (Unix seconds) that these hosts had a part
/// in, the oldest first. Canceled ones are left out.
pub async fn planned(
    conn: &mut PgConnection,
    scope: Option<&[i64]>,
    hosts: Option<&[i64]>,
    from: i64,
    to: i64,
) -> Result<Vec<Planned>, StoreError> {
    Ok(sqlx::query_as!(
        Planned,
        r#"SELECT extract(epoch FROM d.starts_at)::BIGINT AS "from!",
                  extract(epoch FROM coalesce(d.ended_at, d.ends_at))::BIGINT AS "to!", d.reason, d.author,
                  coalesce((SELECT string_agg(t.name, ', ' ORDER BY t.position) FROM downtime_targets t
                            WHERE t.downtime_id = d.id), '') AS "targets!"
           FROM downtimes d
           WHERE d.starts_at < to_timestamp($3::BIGINT) AND coalesce(d.ended_at, d.ends_at) > to_timestamp($4::BIGINT)
             AND (d.ended_at IS NULL OR d.ended_at > d.starts_at)
             AND EXISTS (SELECT 1 FROM downtime_hosts x JOIN hosts h ON h.id = x.host_id WHERE x.downtime_id = d.id
                           AND ($1::bigint[] IS NULL OR h.folder_id = ANY($1))
                           AND ($2::bigint[] IS NULL OR h.id = ANY($2)))
           ORDER BY d.starts_at, d.id LIMIT 1000"#,
        scope,
        hosts,
        to,
        from
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// An entry in the timeline of a problem.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// Its id.
    pub id: i64,
    /// Whose timeline.
    pub problem_id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// What happened.
    pub kind: String,
    /// Who; `None` is Sentinel.
    pub actor: Option<String>,
    /// What was said.
    pub text: String,
    /// More, by kind.
    pub detail: Value,
}

/// The timelines of these problems, the oldest first.
pub async fn entries(conn: &mut PgConnection, problems: &[i64]) -> Result<Vec<Entry>, StoreError> {
    Ok(sqlx::query_as!(
        Entry,
        r#"SELECT id, problem_id, extract(epoch FROM at)::BIGINT AS "at!", kind, actor, text, detail
           FROM problem_events
           WHERE problem_id = ANY($1)
             AND kind IN ('opened', 'severity', 'acknowledged', 'unacknowledged', 'comment', 'ticket', 'closed')
           ORDER BY at, id LIMIT 2000"#,
        problems
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A message that went out about a problem.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// Its problem.
    pub problem_id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// `problem`, `repeat`, `recovery` or `update`.
    pub kind: String,
    /// Who.
    pub who: String,
    /// The channel's name.
    pub channel: String,
    /// It arrived, as far as the other side says.
    pub sent: bool,
}

/// Who was told of these problems, the oldest first.
pub async fn told(conn: &mut PgConnection, problems: &[i64]) -> Result<Vec<Told>, StoreError> {
    Ok(sqlx::query_as!(
        Told,
        r#"SELECT problem_id AS "problem_id!", extract(epoch FROM created_at)::BIGINT AS "at!", kind,
                  recipient AS who, channel, state = 'sent' AS "sent!"
           FROM notifications
           WHERE problem_id = ANY($1) AND state IN ('sent', 'failed')
           ORDER BY created_at, id LIMIT 2000"#,
        problems
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Says what a problem came from; `None` takes it back.
pub async fn set_cause(
    conn: &mut PgConnection,
    problems: &[i64],
    cause: Option<&str>,
) -> Result<(), StoreError> {
    match cause {
        Some(cause) => {
            sqlx::query!(
                "INSERT INTO problem_causes (problem_id, cause) SELECT id, $2 FROM problems WHERE id = ANY($1)
                 ON CONFLICT (problem_id) DO UPDATE SET cause = excluded.cause",
                problems,
                cause
            )
            .execute(&mut *conn)
            .await?
        }
        None => {
            sqlx::query!("DELETE FROM problem_causes WHERE problem_id = ANY($1)", problems)
                .execute(&mut *conn)
                .await?
        }
    };
    Ok(())
}

/// What new reports begin with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Defaults {
    /// Look, if one was saved.
    pub look: Option<Value>,
    /// Parts of a report about an incident.
    pub incident_parts: Option<Value>,
}

/// What new reports begin with.
pub async fn defaults(conn: &mut PgConnection) -> Result<Defaults, StoreError> {
    Ok(
        sqlx::query_as!(Defaults, "SELECT look, incident_parts FROM report_defaults")
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Changes what is given.
pub async fn set_defaults(conn: &mut PgConnection, d: &Defaults) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE report_defaults SET look = coalesce($1, look), incident_parts = coalesce($2, incident_parts)",
        d.look,
        d.incident_parts
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The logo and what kind of picture it is.
pub async fn logo(conn: &mut PgConnection) -> Result<Option<(Vec<u8>, String)>, StoreError> {
    let row = sqlx::query!("SELECT logo, logo_kind FROM report_defaults")
        .fetch_one(&mut *conn)
        .await?;
    Ok(row.logo.zip(row.logo_kind))
}

/// What changes whenever the logo does.
pub async fn logo_version(conn: &mut PgConnection) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT left(md5(logo), 12) FROM report_defaults")
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Replaces the logo, or takes it away.
pub async fn set_logo(conn: &mut PgConnection, logo: Option<(&[u8], &str)>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE report_defaults SET logo = $1, logo_kind = $2",
        logo.map(|l| l.0),
        logo.map(|l| l.1)
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A saved report.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    /// Id.
    pub id: i64,
    /// Everything people set.
    pub content: Value,
    /// The folders it is about; `None`: everything.
    pub folders: Option<Vec<i64>>,
    /// Who made it, while that account exists.
    pub owner_id: Option<i64>,
    /// When it runs next (Unix seconds).
    pub next_at: Option<i64>,
    /// When it last ran.
    pub last_at: Option<i64>,
    /// Why the last run made nothing.
    pub last_error: Option<String>,
    /// The newest report made from it.
    pub last_report: Option<i64>,
    /// Why an email with that one did not go out.
    pub mail_error: Option<String>,
}

/// Every saved report by name, or one.
pub async fn setups(conn: &mut PgConnection, id: Option<i64>) -> Result<Vec<Setup>, StoreError> {
    Ok(sqlx::query_as!(
        Setup,
        r#"SELECT s.id, s.content, s.folders, s.owner_id, extract(epoch FROM s.next_at)::BIGINT AS next_at,
                  extract(epoch FROM s.last_at)::BIGINT AS last_at, s.last_error, r.id AS "last_report?",
                  (SELECT m.answer FROM report_mails m WHERE m.report_id = r.id AND m.state <> 'sent'
                     AND m.answer IS NOT NULL ORDER BY m.id DESC LIMIT 1) AS mail_error
           FROM report_setups s
           LEFT JOIN LATERAL (SELECT x.id FROM reports x WHERE x.setup_id = s.id ORDER BY x.id DESC LIMIT 1) r ON true
           WHERE $1::BIGINT IS NULL OR s.id = $1 ORDER BY lower(s.name)"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What to save of a saved report.
#[derive(Debug, Clone, Copy)]
pub struct NewSetup<'a> {
    /// Its name.
    pub name: &'a str,
    /// Everything people set.
    pub content: &'a Value,
    /// The folders it is about.
    pub folders: Option<&'a [i64]>,
    /// When it runs next (Unix seconds).
    pub next_at: Option<i64>,
}

/// Adds a saved report; returns its id.
pub async fn insert_setup(
    conn: &mut PgConnection,
    s: &NewSetup<'_>,
    owner: (Option<i64>, &str),
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO report_setups (name, content, folders, next_at, owner_id, owner)
         VALUES ($1, $2, $3, to_timestamp($4::BIGINT), $5, $6) RETURNING id",
        s.name,
        s.content,
        s.folders,
        s.next_at,
        owner.0,
        owner.1
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes a saved report.
pub async fn update_setup(conn: &mut PgConnection, id: i64, s: &NewSetup<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE report_setups SET name = $2, content = $3, folders = $4, next_at = to_timestamp($5::BIGINT),
                last_error = NULL, updated_at = now() WHERE id = $1",
        id,
        s.name,
        s.content,
        s.folders,
        s.next_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a saved report. The reports made from it stay.
pub async fn delete_setup(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM report_setups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A saved report whose time has come and that nobody else works on. It stays
/// locked until the transaction ends.
pub async fn due_setup(conn: &mut PgConnection) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM report_setups WHERE next_at <= now() ORDER BY next_at LIMIT 1 FOR UPDATE SKIP LOCKED"
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Says that a saved report ran, how that went, and when it runs next.
pub async fn setup_ran(
    conn: &mut PgConnection,
    id: i64,
    next_at: Option<i64>,
    error: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE report_setups SET last_at = now(), next_at = to_timestamp($2::BIGINT), last_error = left($3, 500)
         WHERE id = $1",
        id,
        next_at,
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A report.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Id.
    pub id: i64,
    /// What it was made from, while that exists.
    pub setup_id: Option<i64>,
    /// `incident` or `period`.
    pub kind: String,
    /// Title.
    pub title: String,
    /// The time it is about, in words.
    pub covers: String,
    /// The folders it is about; `None`: everything.
    pub folders: Option<Vec<i64>>,
    /// What it is made from.
    pub basis: Value,
    /// What people wrote, by part.
    pub words: Value,
    /// It is a draft.
    pub draft: bool,
    /// Version.
    pub version: i32,
    /// When it was made (Unix seconds).
    pub made_at: i64,
    /// By whom; `None`: on its schedule.
    pub made_by: Option<String>,
    /// When it was made final.
    pub final_at: Option<i64>,
    /// When it last went out.
    pub sent_at: Option<i64>,
    /// It goes out once it is final.
    pub send_after: bool,
}

/// Every report, the newest first, or one.
pub async fn reports(conn: &mut PgConnection, id: Option<i64>) -> Result<Vec<Report>, StoreError> {
    Ok(sqlx::query_as!(
        Report,
        r#"SELECT id, setup_id, kind, title, covers, folders, basis, words, paper IS NULL AS "draft!", version,
                  extract(epoch FROM made_at)::BIGINT AS "made_at!", made_by,
                  extract(epoch FROM final_at)::BIGINT AS final_at, extract(epoch FROM sent_at)::BIGINT AS sent_at,
                  send_after
           FROM reports WHERE $1::BIGINT IS NULL OR id = $1 ORDER BY made_at DESC, id DESC LIMIT 5000"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A report to add.
#[derive(Debug, Clone, Copy)]
pub struct NewReport<'a> {
    /// What it is made from.
    pub setup_id: Option<i64>,
    /// `incident` or `period`.
    pub kind: &'a str,
    /// Title.
    pub title: &'a str,
    /// The time it is about, in words.
    pub covers: &'a str,
    /// The folders it is about.
    pub folders: Option<&'a [i64]>,
    /// What it is made from.
    pub basis: &'a Value,
    /// The problems it is about.
    pub problems: &'a [i64],
    /// Who made it: account and name. `None`: its schedule.
    pub by: Option<(Option<i64>, &'a str)>,
    /// It goes out once it is final.
    pub send_after: bool,
}

/// Adds a draft; returns its id.
pub async fn insert_report(conn: &mut PgConnection, r: &NewReport<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO reports (setup_id, kind, title, covers, folders, basis, made_by_id, made_by, send_after)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
        r.setup_id,
        r.kind,
        r.title,
        r.covers,
        r.folders,
        r.basis,
        r.by.and_then(|b| b.0),
        r.by.map(|b| b.1),
        r.send_after
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO report_problems (report_id, problem_id) SELECT $1, id FROM problems WHERE id = ANY($2)",
        id,
        r.problems
    )
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// The problems a report is about, the oldest first.
pub async fn problems_of(conn: &mut PgConnection, report: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT problem_id FROM report_problems WHERE report_id = $1 ORDER BY problem_id",
        report
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Locks a report until the transaction ends, so that changes to it come one
/// after the other.
pub async fn lock_report(conn: &mut PgConnection, id: i64) -> Result<Option<Report>, StoreError> {
    sqlx::query!("SELECT id FROM reports WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(reports(conn, Some(id)).await?.pop())
}

/// Changes a draft.
pub async fn update_draft(
    conn: &mut PgConnection,
    id: i64,
    title: &str,
    basis: &Value,
    words: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE reports SET title = $2, basis = $3, words = $4 WHERE id = $1 AND paper IS NULL",
        id,
        title,
        basis,
        words
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Makes a draft final.
pub async fn finish(
    conn: &mut PgConnection,
    id: i64,
    paper: &Value,
    folders: Option<&[i64]>,
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE reports SET paper = $2, folders = $3, final_at = to_timestamp($4::BIGINT) WHERE id = $1 AND paper IS NULL",
        id,
        paper,
        folders,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Makes a final report a draft again, as a new version, and keeps the old one.
pub async fn reopen(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO report_versions (report_id, version, paper, final_at)
         SELECT id, version, paper, final_at FROM reports WHERE id = $1 AND paper IS NOT NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE reports SET version = version + 1, paper = NULL, final_at = NULL WHERE id = $1 AND paper IS NOT NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A final report as it was made: this version, or the newest.
pub async fn paper(
    conn: &mut PgConnection,
    id: i64,
    version: Option<i32>,
) -> Result<Option<Value>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT paper AS "paper!" FROM (
               SELECT version, paper FROM reports WHERE id = $1 AND paper IS NOT NULL
               UNION ALL SELECT version, paper FROM report_versions WHERE report_id = $1
           ) v WHERE $2::INT IS NULL OR version = $2 ORDER BY version DESC LIMIT 1"#,
        id,
        version
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The versions before this one, with when each was final (Unix seconds).
pub async fn versions(conn: &mut PgConnection, id: i64) -> Result<Vec<(i32, i64)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT version, extract(epoch FROM final_at)::BIGINT AS "at!" FROM report_versions
           WHERE report_id = $1 ORDER BY version"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.version, r.at)).collect())
}

/// Deletes a report with its versions. Its follow-ups stay.
pub async fn delete_report(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM reports WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Something that is still to do after an incident.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FollowUp {
    /// Id.
    pub id: i64,
    /// Its report, while that exists.
    pub report_id: Option<i64>,
    /// The report's title.
    pub report: Option<String>,
    /// The folders its report was about.
    pub folders: Option<Vec<i64>>,
    /// What.
    pub text: String,
    /// Who.
    pub owner: String,
    /// The day it is due, `YYYY-MM-DD`.
    pub due: Option<String>,
    /// Ticket.
    pub ticket: String,
    /// When it was made (Unix seconds).
    pub created_at: i64,
    /// When it was done.
    pub done_at: Option<i64>,
}

/// Follow-ups, open ones first and by day: all, those of one report, or one.
pub async fn follow_ups(
    conn: &mut PgConnection,
    report: Option<i64>,
    id: Option<i64>,
) -> Result<Vec<FollowUp>, StoreError> {
    Ok(sqlx::query_as!(
        FollowUp,
        r#"SELECT f.id, f.report_id, r.title AS "report?", f.folders, f.text, f.owner,
                  to_char(f.due, 'YYYY-MM-DD') AS due, f.ticket, extract(epoch FROM f.created_at)::BIGINT AS "created_at!",
                  extract(epoch FROM f.done_at)::BIGINT AS done_at
           FROM follow_ups f LEFT JOIN reports r ON r.id = f.report_id
           WHERE ($1::BIGINT IS NULL OR f.report_id = $1) AND ($2::BIGINT IS NULL OR f.id = $2)
           ORDER BY f.done_at IS NOT NULL, f.done_at DESC, f.due NULLS LAST, f.id LIMIT 5000"#,
        report,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds a follow-up; returns its id.
pub async fn insert_follow_up(conn: &mut PgConnection, f: &FollowUp) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO follow_ups (report_id, folders, text, owner, due, ticket)
         VALUES ($1, $2, $3, $4, $5::TEXT::DATE, $6) RETURNING id",
        f.report_id,
        f.folders.as_deref(),
        f.text,
        f.owner,
        f.due,
        f.ticket
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes a follow-up.
pub async fn update_follow_up(conn: &mut PgConnection, f: &FollowUp) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE follow_ups SET text = $2, owner = $3, due = $4::TEXT::DATE, ticket = $5,
                done_at = to_timestamp($6::BIGINT) WHERE id = $1",
        f.id,
        f.text,
        f.owner,
        f.due,
        f.ticket,
        f.done_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a follow-up.
pub async fn delete_follow_up(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM follow_ups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// An email with a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    /// Id.
    pub id: i64,
    /// Its report.
    pub report_id: i64,
    /// To whom.
    pub address: String,
    /// What the sender wrote.
    pub note: String,
    /// `pdf`, `docx`; none: only says that a draft waits.
    pub formats: Vec<String>,
    /// Tries, with this one.
    pub attempts: i32,
}

/// Queues an email; returns its id.
pub async fn queue_mail(
    conn: &mut PgConnection,
    report: i64,
    address: &str,
    note: &str,
    formats: &[String],
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO report_mails (report_id, address, note, formats) VALUES ($1, $2, $3, $4) RETURNING id",
        report,
        address,
        note,
        formats
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Takes an email that is due, or this one, for the next ten minutes.
pub async fn claim_mail(conn: &mut PgConnection, id: Option<i64>) -> Result<Option<Mail>, StoreError> {
    Ok(sqlx::query_as!(
        Mail,
        "UPDATE report_mails SET attempts = attempts + 1, due_at = now() + interval '10 minutes'
         WHERE id = (SELECT id FROM report_mails WHERE state = 'queued' AND due_at <= now()
                       AND ($1::BIGINT IS NULL OR id = $1) ORDER BY due_at LIMIT 1 FOR UPDATE SKIP LOCKED)
         RETURNING id, report_id, address, note, formats, attempts",
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// How sending an email went: `None` it is out, else why not and in how many
/// seconds to try again (`None`: never).
pub async fn mail_tried(
    conn: &mut PgConnection,
    m: &Mail,
    failed: Option<(&str, Option<i64>)>,
) -> Result<(), StoreError> {
    let state = match failed {
        None => "sent",
        Some((_, Some(_))) => "queued",
        Some((_, None)) => "failed",
    };
    sqlx::query!(
        "UPDATE report_mails SET state = $2, answer = left($3, 500), due_at = now() + make_interval(secs => $4)
         WHERE id = $1",
        m.id,
        state,
        failed.map(|f| f.0),
        failed.and_then(|f| f.1).unwrap_or_default() as f64
    )
    .execute(&mut *conn)
    .await?;
    if failed.is_none() && !m.formats.is_empty() {
        sqlx::query!("UPDATE reports SET sent_at = now() WHERE id = $1", m.report_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// What these folders, host groups and tag choices are called, in that order.
/// Those that are gone are left out.
pub async fn names(
    conn: &mut PgConnection,
    folders: &[i64],
    groups: &[i64],
    choices: &[i64],
) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT x.name AS "name!" FROM (
               SELECT 1 AS n, name FROM folders WHERE id = ANY($1)
               UNION ALL SELECT 2, name FROM host_groups WHERE id = ANY($2)
               UNION ALL SELECT 3, name FROM tag_choices WHERE id = ANY($3)
           ) x ORDER BY x.n, lower(x.name)"#,
        folders,
        groups,
        choices
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What these people are called, by name.
pub async fn people(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT id, coalesce(nullif(display_name, ''), username) AS "name!" FROM users WHERE id = ANY($1)
           ORDER BY 2"#,
        ids
    );
    Ok(rows
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(|r| (r.id, r.name))
        .collect())
}

/// What a person said that a problem came from.
pub async fn cause(conn: &mut PgConnection, problem: i64) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT cause FROM problem_causes WHERE problem_id = $1", problem)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Everyone who can get a report by email, by name.
pub async fn reachable(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT id, coalesce(nullif(display_name, ''), username) AS "name!" FROM users
           WHERE email IS NOT NULL AND NOT disabled ORDER BY lower(coalesce(nullif(display_name, ''), username))"#
    );
    Ok(rows
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(|r| (r.id, r.name))
        .collect())
}

/// When the first host or problem came (Unix seconds).
pub async fn since(conn: &mut PgConnection) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT extract(epoch FROM least((SELECT min(created_at) FROM hosts), (SELECT min(opened_at) FROM problems)))::BIGINT"
    )
    .fetch_one(&mut *conn)
    .await?)
}
