//! Tickets at a service desk (migration 0055): the desk's settings, the
//! tickets, the problems they are about, and what the desk still has to
//! hear. Developer notes: `v2/docs/dev/ticketing.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// A service desk.
#[derive(Debug, Clone, PartialEq)]
pub struct Desk {
    /// Id.
    pub id: i64,
    /// It is in use.
    pub enabled: bool,
    /// Settings.
    pub settings: Value,
    /// What it signs in with, sealed; `None`: not connected.
    pub secrets: Option<Vec<u8>>,
    /// Nothing is sent until then (Unix seconds).
    pub paused_until: Option<i64>,
    /// What went wrong last, if nothing went well since.
    pub last_error: Option<String>,
}

/// The desk of a kind, if it was ever set up.
pub async fn desk(conn: &mut PgConnection, kind: &str) -> Result<Option<Desk>, StoreError> {
    Ok(sqlx::query_as!(
        Desk,
        "SELECT id, enabled, settings, secrets, last_error,
                extract(epoch FROM CASE WHEN paused_until > now() THEN paused_until END)::BIGINT AS paused_until
         FROM ticket_desks WHERE kind = $1",
        kind
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The same, locked for a change.
pub async fn lock_desk(conn: &mut PgConnection, kind: &str) -> Result<Option<Desk>, StoreError> {
    sqlx::query!("SELECT id FROM ticket_desks WHERE kind = $1 FOR UPDATE", kind)
        .fetch_optional(&mut *conn)
        .await?;
    desk(conn, kind).await
}

/// Saves a desk and lets it try again at once.
pub async fn save_desk(
    conn: &mut PgConnection,
    kind: &str,
    enabled: bool,
    settings: &Value,
    secrets: Option<&[u8]>,
) -> Result<(), StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO ticket_desks (kind, enabled, settings, secrets) VALUES ($1, $2, $3, $4)
         ON CONFLICT (kind) DO UPDATE SET enabled = $2, settings = $3, secrets = $4, paused_until = NULL,
             last_error = NULL, updated_at = now()
         RETURNING id",
        kind,
        enabled,
        settings,
        secrets
    )
    .fetch_one(&mut *conn)
    .await?;
    if !enabled || secrets.is_none() {
        sqlx::query!(
            "DELETE FROM ticket_jobs j USING tickets t WHERE t.id = j.ticket_id AND t.desk_id = $1",
            id
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE tickets SET state = 'canceled' WHERE desk_id = $1 AND state = 'new'",
            id
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Notes that the desk answered (`None`) or what went wrong; `pause`:
/// seconds to leave it alone.
pub async fn desk_said(
    conn: &mut PgConnection,
    id: i64,
    error: Option<&str>,
    pause: Option<i32>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE ticket_desks SET last_error = $2, last_error_at = CASE WHEN $2::TEXT IS NOT NULL THEN now() END,
                paused_until = now() + make_interval(secs => $3)
         WHERE id = $1 AND (last_error IS DISTINCT FROM $2 OR $3::FLOAT8 IS NOT NULL OR paused_until IS NOT NULL)",
        id,
        error,
        pause.map(f64::from)
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// Id here.
    pub id: i64,
    /// Id at the desk, once it is open there.
    pub remote_id: Option<String>,
    /// Number people use.
    pub number: Option<String>,
    /// Its page.
    pub url: Option<String>,
    /// Subject it was opened with.
    pub subject: String,
    /// Department it was opened in.
    pub department: Option<String>,
    /// `new`, `open`, `on_hold`, `closed`, `gone`, `failed` or `canceled`.
    pub state: String,
    /// The desk's word for it.
    pub status: Option<String>,
    /// Who has it.
    pub assignee: Option<String>,
    /// It waits for a person to say what fixed it.
    pub waits: bool,
    /// Since when an attempt may have worked (Unix seconds).
    pub tried_from: Option<i64>,
    /// Comments when they were last read.
    pub comments: i64,
}

/// A ticket.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Ticket>, StoreError> {
    Ok(sqlx::query_as!(
        Ticket,
        "SELECT id, remote_id, number, url, subject, department, state, status, assignee, waits,
                extract(epoch FROM tried_from)::BIGINT AS tried_from, comments
         FROM tickets WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The ticket Sentinel opened for a problem.
pub async fn of_problem(conn: &mut PgConnection, problem_id: i64) -> Result<Option<Ticket>, StoreError> {
    let id = sqlx::query_scalar!(
        "SELECT ticket_id FROM ticket_problems WHERE problem_id = $1",
        problem_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => get(conn, id).await,
        None => Ok(None),
    }
}

/// Whether a problem has a ticket already, also one that a person entered.
pub async fn has_ticket(conn: &mut PgConnection, problem_id: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT p.ticket IS NOT NULL OR EXISTS (
               SELECT 1 FROM ticket_problems l JOIN tickets t ON t.id = l.ticket_id
               WHERE l.problem_id = p.id AND t.state NOT IN ('gone', 'failed', 'canceled')) AS "has!"
           FROM problems p WHERE p.id = $1"#,
        problem_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or(false))
}

/// The last ticket for the same thing: still open, or closed within so many
/// hours.
pub async fn earlier(
    conn: &mut PgConnection,
    problem_id: i64,
    hours: i32,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT t.id FROM problems p
         JOIN problems q ON q.host_id = p.host_id AND q.service = p.service AND q.trigger = p.trigger AND q.id < p.id
         JOIN ticket_problems l ON l.problem_id = q.id
         JOIN tickets t ON t.id = l.ticket_id
         WHERE p.id = $1 AND (t.state IN ('new', 'open', 'on_hold')
               OR (t.state = 'closed' AND t.closed_at > now() - make_interval(hours => $2)))
         ORDER BY q.id DESC LIMIT 1",
        problem_id,
        hours
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Makes a ticket that is not open yet.
pub async fn create(conn: &mut PgConnection, desk_id: i64) -> Result<i64, StoreError> {
    Ok(
        sqlx::query_scalar!("INSERT INTO tickets (desk_id) VALUES ($1) RETURNING id", desk_id)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Says that a ticket is about a problem.
pub async fn link(conn: &mut PgConnection, problem_id: i64, ticket_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO ticket_problems (problem_id, ticket_id) VALUES ($1, $2)
         ON CONFLICT (problem_id) DO UPDATE SET ticket_id = $2",
        problem_id,
        ticket_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A person took over the ticket of a problem: Sentinel leaves the one it
/// opened alone. One that is not open yet is not opened.
pub async fn unlink(conn: &mut PgConnection, problem_id: i64) -> Result<(), StoreError> {
    let Some(t) = of_problem(conn, problem_id).await? else {
        return Ok(());
    };
    sqlx::query!("DELETE FROM ticket_problems WHERE problem_id = $1", problem_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "DELETE FROM ticket_jobs WHERE problem_id = $1 AND ticket_id = $2",
        problem_id,
        t.id
    )
    .execute(&mut *conn)
    .await?;
    if t.state == "new" {
        set_state(conn, t.id, "canceled").await?;
    }
    Ok(())
}

/// Links a problem to the ticket whose number it has now, if Sentinel had
/// opened that one for it (migration 0063). The desk then hears what it
/// missed. The caller adds a `ticket` event with the key `linked`.
pub async fn relink(conn: &mut PgConnection, problem_id: i64) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT relink_ticket($1) AS "done!""#, problem_id)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Problems a ticket is about, oldest first.
pub async fn problems(conn: &mut PgConnection, ticket_id: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT problem_id FROM ticket_problems WHERE ticket_id = $1 ORDER BY problem_id",
        ticket_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Queues `open` or `again`.
pub async fn queue(
    conn: &mut PgConnection,
    ticket_id: i64,
    kind: &str,
    problem_id: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO ticket_jobs (ticket_id, kind, problem_id) VALUES ($1, $2, $3)",
        ticket_id,
        kind,
        problem_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Something the desk still has to hear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// Id.
    pub id: i64,
    /// Its ticket.
    pub ticket_id: i64,
    /// `open`, `again` or `event`.
    pub kind: String,
    /// The problem.
    pub problem_id: i64,
    /// What happened to it.
    pub event_id: Option<i64>,
    /// How many tries, with this one.
    pub attempts: i32,
    /// It is too old to try again after this one.
    pub last: bool,
}

/// The oldest job that is due and first in line for its ticket. No other
/// takes it for `lease` seconds.
pub async fn next_job(conn: &mut PgConnection, desk_id: i64, lease: i32) -> Result<Option<Job>, StoreError> {
    Ok(sqlx::query_as!(
        Job,
        r#"UPDATE ticket_jobs SET attempts = attempts + 1, due_at = now() + make_interval(secs => $2)
           WHERE id = (SELECT j.id FROM ticket_jobs j JOIN tickets t ON t.id = j.ticket_id
                       WHERE t.desk_id = $1 AND j.due_at <= now()
                         AND NOT EXISTS (SELECT 1 FROM ticket_jobs f
                                         WHERE f.ticket_id = j.ticket_id AND f.id < j.id)
                       ORDER BY j.id LIMIT 1 FOR UPDATE OF j SKIP LOCKED)
           RETURNING id, ticket_id, kind, problem_id, event_id, attempts, give_up_at <= now() AS "last!""#,
        desk_id,
        f64::from(lease)
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Tries a job again in so many seconds; `free`: this try does not count.
pub async fn later(conn: &mut PgConnection, id: i64, seconds: i32, free: bool) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE ticket_jobs SET due_at = now() + make_interval(secs => $2),
                attempts = attempts - CASE WHEN $3 THEN 1 ELSE 0 END WHERE id = $1",
        id,
        f64::from(seconds),
        free
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A job is done, or given up.
pub async fn done(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM ticket_jobs WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Tickets opened in the last hour.
pub async fn opened_lately(conn: &mut PgConnection, desk_id: i64) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM tickets
           WHERE desk_id = $1 AND remote_id IS NOT NULL AND created_at > now() - interval '1 hour'"#,
        desk_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Notes that an attempt to open a ticket starts now; `tried` `false`: that
/// the last one surely did not work.
pub async fn trying(
    conn: &mut PgConnection,
    id: i64,
    subject: &str,
    department: &str,
    tried: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE tickets SET subject = $2, department = $3,
                tried_from = CASE WHEN $4 THEN now() END WHERE id = $1",
        id,
        subject,
        department,
        tried
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether a ticket at the desk is one of Sentinel's.
pub async fn is_known(conn: &mut PgConnection, desk_id: i64, remote_id: &str) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM tickets WHERE desk_id = $1 AND remote_id = $2) AS "known!""#,
        desk_id,
        remote_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A ticket as the desk has it now.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// Id at the desk.
    pub remote_id: &'a str,
    /// Number.
    pub number: &'a str,
    /// Its page.
    pub url: Option<&'a str>,
    /// `open`, `on_hold` or `closed`.
    pub state: &'a str,
    /// The desk's word for it.
    pub status: &'a str,
    /// Who has it.
    pub assignee: Option<&'a str>,
}

/// Saves how the desk has a ticket.
pub async fn seen(conn: &mut PgConnection, id: i64, s: &Seen<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE tickets SET remote_id = $2, number = $3, url = coalesce($4, url), state = $5, status = $6,
                assignee = coalesce($7, assignee), checked_at = now(), tried_from = NULL,
                closed_at = CASE WHEN $5 = 'closed' THEN coalesce(closed_at, now()) END
         WHERE id = $1",
        id,
        s.remote_id,
        s.number,
        s.url,
        s.state,
        s.status,
        s.assignee
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Sets only the state: `gone`, `failed` or `canceled`. The desk need not
/// hear anything more about it.
pub async fn set_state(conn: &mut PgConnection, id: i64, state: &str) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM ticket_jobs WHERE ticket_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE tickets SET state = $2, waits = false WHERE id = $1",
        id,
        state
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether a ticket waits for a person to say what fixed it.
pub async fn set_waits(conn: &mut PgConnection, id: i64, waits: bool) -> Result<(), StoreError> {
    sqlx::query!("UPDATE tickets SET waits = $2 WHERE id = $1", id, waits)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The open ticket nobody looked at for the longest time, at least so many
/// seconds, without anything on its way. Counts as looked at from now on.
pub async fn next_check(
    conn: &mut PgConnection,
    desk_id: i64,
    seconds: i32,
) -> Result<Option<Ticket>, StoreError> {
    let id = sqlx::query_scalar!(
        "UPDATE tickets SET checked_at = now()
         WHERE id = (SELECT t.id FROM tickets t
                     WHERE t.desk_id = $1 AND t.state IN ('open', 'on_hold') AND t.remote_id IS NOT NULL
                       AND t.checked_at <= now() - make_interval(secs => $2)
                       AND NOT EXISTS (SELECT 1 FROM ticket_jobs j WHERE j.ticket_id = t.id)
                     ORDER BY t.checked_at LIMIT 1)
         RETURNING id",
        desk_id,
        f64::from(seconds)
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => get(conn, id).await,
        None => Ok(None),
    }
}

/// Notes a comment from the desk; false when it was noted before.
pub async fn new_comment(conn: &mut PgConnection, id: i64, remote_id: &str) -> Result<bool, StoreError> {
    let r = sqlx::query!(
        "INSERT INTO ticket_comments (ticket_id, remote_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        id,
        remote_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// How many comments the desk counted when they were read.
pub async fn set_comments(conn: &mut PgConnection, id: i64, count: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE tickets SET comments = $2 WHERE id = $1", id, count)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Something that happened to a problem, for a ticket.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Id.
    pub id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// Kind, as in `problem_events`.
    pub kind: String,
    /// The name people know, or else the sign-in name; `None`: Sentinel.
    pub actor: Option<String>,
    /// What was said.
    pub text: String,
    /// More, by kind.
    pub detail: Value,
}

/// What happened to a problem, oldest first, as far as a ticket tells it.
pub async fn events(conn: &mut PgConnection, problem_id: i64) -> Result<Vec<Event>, StoreError> {
    Ok(sqlx::query_as!(
        Event,
        r#"SELECT e.id, extract(epoch FROM e.at)::BIGINT AS "at!", e.kind,
                  coalesce(nullif(u.display_name, ''), e.actor) AS actor, e.text, e.detail
           FROM problem_events e LEFT JOIN users u ON u.id = e.actor_id
           WHERE e.problem_id = $1
             AND e.kind IN ('opened', 'severity', 'acknowledged', 'unacknowledged', 'comment', 'closed')
           ORDER BY e.at, e.id LIMIT 1000"#,
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Deletes tickets that are over for so many days and whose problems are
/// gone; the desk keeps them.
pub async fn purge(conn: &mut PgConnection, days: i32) -> Result<u64, StoreError> {
    let r = sqlx::query!(
        "DELETE FROM tickets t
         WHERE t.state IN ('closed', 'gone', 'failed', 'canceled')
           AND t.checked_at < now() - make_interval(days => $1)
           AND NOT EXISTS (SELECT 1 FROM ticket_problems l WHERE l.ticket_id = t.id)",
        days
    )
    .execute(&mut *conn)
    .await?;
    Ok(r.rows_affected())
}
