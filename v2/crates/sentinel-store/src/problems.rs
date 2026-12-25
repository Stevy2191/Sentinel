//! Check status and problems (migration 0019). The ingest pipeline is the
//! only writer of `check_status` (#33) and opens and closes problems from
//! the state engine's events; one open problem per (host, service,
//! trigger) (#24). Developer notes: `v2/docs/dev/ingest.md`.

use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::StoreError;
use crate::audit::Actor;

/// What a problem is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProblemKey<'a> {
    /// The host.
    pub host_id: i64,
    /// The service; `""` for the host check.
    pub service: &'a str,
    /// The trigger; `""` for the check's own state.
    pub trigger: &'a str,
}

/// A problem row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Service (`""` = host check).
    pub service: String,
    /// Trigger (`""` = the check's state).
    pub trigger: String,
    /// `information` to `disaster`.
    pub severity: String,
    /// Latest output.
    pub output: String,
    /// Opened (seconds since the epoch).
    pub opened_at: i64,
    /// Last severity or output change.
    pub last_change_at: i64,
    /// Times raised while open.
    pub times_fired: i32,
    /// People were told.
    pub announced: bool,
    /// Latest state not told yet.
    pub held: bool,
    /// Closed (seconds), if closed.
    pub closed_at: Option<i64>,
    /// Why it closed.
    pub close_note: String,
}

/// The open problem for a key, if any, locked for update.
pub async fn open_for(conn: &mut PgConnection, key: &ProblemKey<'_>) -> Result<Option<Problem>, StoreError> {
    Ok(sqlx::query_as!(
        Problem,
        r#"SELECT id, host_id, service, trigger, severity, output,
                  extract(epoch FROM opened_at)::BIGINT AS "opened_at!",
                  extract(epoch FROM last_change_at)::BIGINT AS "last_change_at!",
                  times_fired, announced, held,
                  extract(epoch FROM closed_at)::BIGINT AS closed_at, close_note
           FROM problems WHERE host_id = $1 AND service = $2 AND trigger = $3 AND closed_at IS NULL
           FOR UPDATE"#,
        key.host_id,
        key.service,
        key.trigger
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Opens a problem. If one is already open for the key, it is updated and
/// its `times_fired` goes up instead (#24). Returns (id, newly opened).
pub async fn open(
    conn: &mut PgConnection,
    key: &ProblemKey<'_>,
    severity: &str,
    output: &str,
    at: i64,
    announced: bool,
    held: bool,
) -> Result<(i64, bool), StoreError> {
    let row = sqlx::query!(
        r#"INSERT INTO problems (host_id, service, trigger, severity, output, opened_at, last_change_at,
                                 announced, held)
           VALUES ($1, $2, $3, $4, $5, to_timestamp($6::BIGINT), to_timestamp($6::BIGINT), $7, $8)
           ON CONFLICT (host_id, service, trigger) WHERE closed_at IS NULL
           DO UPDATE SET times_fired = problems.times_fired + 1, severity = EXCLUDED.severity,
                         output = EXCLUDED.output, last_change_at = EXCLUDED.last_change_at,
                         announced = problems.announced OR EXCLUDED.announced, held = EXCLUDED.held
           RETURNING id, (xmax = 0) AS "inserted!""#,
        key.host_id,
        key.service,
        key.trigger,
        severity,
        output,
        at,
        announced,
        held
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((row.id, row.inserted))
}

/// Changes the open problem's severity, output and notice flags. False if
/// none is open.
pub async fn update(
    conn: &mut PgConnection,
    key: &ProblemKey<'_>,
    severity: &str,
    output: &str,
    at: i64,
    announced: bool,
    held: bool,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE problems SET severity = $4, output = $5, last_change_at = to_timestamp($6::BIGINT),
                announced = $7, held = $8
         WHERE host_id = $1 AND service = $2 AND trigger = $3 AND closed_at IS NULL",
        key.host_id,
        key.service,
        key.trigger,
        severity,
        output,
        at,
        announced,
        held
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Closes the open problem for a key. False if none was open.
pub async fn close(
    conn: &mut PgConnection,
    key: &ProblemKey<'_>,
    at: i64,
    note: &str,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE problems SET closed_at = to_timestamp($4::BIGINT), close_note = $5
         WHERE host_id = $1 AND service = $2 AND trigger = $3 AND closed_at IS NULL",
        key.host_id,
        key.service,
        key.trigger,
        at,
        note
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Closes every open problem of a host with a note (pause, disable; #30).
/// Returns how many.
pub async fn close_host(conn: &mut PgConnection, host_id: i64, note: &str) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "UPDATE problems SET closed_at = now(), close_note = $2 WHERE host_id = $1 AND closed_at IS NULL",
        host_id,
        note
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Closes one service's open problems with a note (pause, disable,
/// removal). Returns how many closed.
pub async fn close_service(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    note: &str,
) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "UPDATE problems SET closed_at = now(), close_note = $3
         WHERE host_id = $1 AND service = $2 AND closed_at IS NULL",
        host_id,
        service,
        note
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Drops one service's stored result, so it starts at PENDING.
pub async fn clear_service_status(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM check_status WHERE host_id = $1 AND service = $2",
        host_id,
        service
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Open problems, newest first; one host's with `Some`.
pub async fn list_open(conn: &mut PgConnection, host_id: Option<i64>) -> Result<Vec<Problem>, StoreError> {
    Ok(sqlx::query_as!(
        Problem,
        r#"SELECT id, host_id, service, trigger, severity, output,
                  extract(epoch FROM opened_at)::BIGINT AS "opened_at!",
                  extract(epoch FROM last_change_at)::BIGINT AS "last_change_at!",
                  times_fired, announced, held,
                  extract(epoch FROM closed_at)::BIGINT AS closed_at, close_note
           FROM problems WHERE closed_at IS NULL AND ($1::BIGINT IS NULL OR host_id = $1)
           ORDER BY opened_at DESC, id DESC"#,
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A check's stored engine status (JSON), locked for update.
pub async fn status(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
) -> Result<Option<Value>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT status FROM check_status WHERE host_id = $1 AND service = $2 FOR UPDATE",
        host_id,
        service
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Checks of a host that are not OK, with their state word.
pub async fn troubled(conn: &mut PgConnection, host_id: i64) -> Result<Vec<(String, String)>, StoreError> {
    let rows = sqlx::query!(
        "SELECT service, state FROM check_status
         WHERE host_id = $1 AND service <> '' AND state IN ('WARNING', 'CRITICAL')",
        host_id
    );
    let rows = rows.fetch_all(&mut *conn).await?;
    Ok(rows.into_iter().map(|r| (r.service, r.state)).collect())
}

/// What is stored for a check.
#[derive(Debug, Clone, Copy)]
pub struct StatusRow<'a> {
    /// State word (`OK`, `DOWN` ...).
    pub state: &'a str,
    /// `soft` or `hard`.
    pub state_type: &'a str,
    /// Output.
    pub output: &'a str,
    /// Last result (seconds).
    pub last_check: Option<i64>,
    /// The engine's whole status.
    pub status: &'a Value,
}

/// Saves a check's status.
pub async fn save_status(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    row: &StatusRow<'_>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         VALUES ($1, $2, $3, $4, $5, to_timestamp($6::BIGINT), $7)
         ON CONFLICT (host_id, service) DO UPDATE SET state = $3, state_type = $4, output = $5,
             last_check = to_timestamp($6::BIGINT), status = $7, gone_at = NULL, updated_at = now()",
        host_id,
        service,
        row.state,
        row.state_type,
        row.output,
        row.last_check,
        row.status
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What a check looks at is not there any more: its open problems close with
/// `output` as their note, and it waits (PENDING) in case it comes back.
/// Later it only notes that this was seen again.
pub async fn gone(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    at: i64,
    output: &str,
) -> Result<bool, StoreError> {
    let still = sqlx::query!(
        "UPDATE check_status SET last_check = to_timestamp($3::BIGINT)
         WHERE host_id = $1 AND service = $2 AND gone_at IS NOT NULL",
        host_id,
        service,
        at
    )
    .execute(&mut *conn)
    .await?;
    if still.rows_affected() > 0 {
        return Ok(false);
    }
    close_service(&mut *conn, host_id, service, output).await?;
    sqlx::query!(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status, gone_at)
         VALUES ($1, $2, 'PENDING', 'hard', $4, to_timestamp($3::BIGINT), '{}', to_timestamp($3::BIGINT))
         ON CONFLICT (host_id, service) DO UPDATE
         SET state = EXCLUDED.state, state_type = EXCLUDED.state_type, output = EXCLUDED.output,
             last_check = EXCLUDED.last_check, status = EXCLUDED.status, gone_at = EXCLUDED.gone_at,
             updated_at = now()",
        host_id,
        service,
        at,
        output
    )
    .execute(&mut *conn)
    .await?;
    Ok(true)
}

/// Forgets a host's check status (paused, disabled: it starts PENDING
/// when enabled again).
pub async fn clear_status(conn: &mut PgConnection, host_id: i64) -> Result<u64, StoreError> {
    let done = sqlx::query!("DELETE FROM check_status WHERE host_id = $1", host_id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected())
}

/// The check's state changed (not only its output) while its problem is
/// open: an acknowledgement meant to last until then ends, and so does a
/// severity set by hand.
pub async fn state_changed(conn: &mut PgConnection, key: &ProblemKey<'_>) -> Result<(), StoreError> {
    let ended = sqlx::query_scalar!(
        "UPDATE problems SET acked_at = NULL, acked_by = NULL, acked_by_id = NULL
         WHERE host_id = $1 AND service = $2 AND trigger = $3 AND closed_at IS NULL
           AND acked_at IS NOT NULL AND NOT ack_sticky RETURNING id",
        key.host_id,
        key.service,
        key.trigger
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = ended {
        add_event(conn, id, "unacknowledged", None, "The state changed", &json!({})).await?;
    }
    sqlx::query!(
        "UPDATE problems SET own_severity = NULL
         WHERE host_id = $1 AND service = $2 AND trigger = $3 AND closed_at IS NULL
           AND own_severity IS NOT NULL",
        key.host_id,
        key.service,
        key.trigger
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// What people do with a problem

/// Adds to a problem's timeline. `None` is Sentinel itself.
pub async fn add_event(
    conn: &mut PgConnection,
    problem_id: i64,
    kind: &str,
    actor: Option<&Actor>,
    text: &str,
    detail: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO problem_events (problem_id, kind, actor_id, actor, text, detail)
         VALUES ($1, $2, $3, $4, $5, $6)",
        problem_id,
        kind,
        actor.and_then(|a| a.id),
        actor.map(|a| a.name.as_str()),
        text,
        detail
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// An entry of a problem's timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Id; higher is newer.
    pub id: i64,
    /// When (UTC, RFC 3339).
    pub at: String,
    /// What happened (`opened`, `acknowledged`...).
    pub kind: String,
    /// Who; `None` is Sentinel itself.
    pub actor: Option<String>,
    /// What was said.
    pub text: String,
    /// More, by kind.
    pub detail: Value,
}

/// A problem's timeline, oldest first.
pub async fn events(conn: &mut PgConnection, problem_id: i64) -> Result<Vec<Event>, StoreError> {
    Ok(sqlx::query_as!(
        Event,
        r#"SELECT id, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  kind, actor, text, detail
           FROM problem_events WHERE problem_id = $1 ORDER BY at, id LIMIT 1000"#,
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What decides whether something may be done with a problem.
#[derive(Debug, Clone)]
pub struct Target {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The host's folder.
    pub folder_id: i64,
    /// Service (`""` = host check).
    pub service: String,
    /// Trigger (`""` = the check's own state).
    pub trigger: String,
    /// It is open.
    pub open: bool,
    /// Somebody has it.
    pub acked: bool,
    /// Severity as shown.
    pub severity: String,
    /// Nobody is told for now.
    pub suppressed: bool,
    /// Its trigger, if that still exists.
    pub trigger_id: Option<i64>,
    /// That trigger lets people close its problem.
    pub manual_close: bool,
}

/// These problems, locked, by id.
pub async fn targets(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<Target>, StoreError> {
    Ok(sqlx::query_as!(
        Target,
        r#"SELECT p.id, p.host_id, h.name AS "host!", h.folder_id AS "folder_id!", p.service, p.trigger,
                  p.closed_at IS NULL AS "open!", p.acked_at IS NOT NULL AS "acked!",
                  p.shown_severity AS severity,
                  coalesce(p.suppressed_until > now(), false) AS "suppressed!",
                  t.id AS "trigger_id?", coalesce(t.manual_close, false) AS "manual_close!"
           FROM problems p
           JOIN problem_hosts h ON h.id = p.host_id
           LEFT JOIN triggers t ON p.trigger <> '' AND t.host_id = p.host_id AND t.name = p.trigger
           WHERE p.id = ANY($1) ORDER BY p.id FOR UPDATE OF p"#,
        ids
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Marks a problem as somebody's.
pub async fn acknowledge(
    conn: &mut PgConnection,
    id: i64,
    actor: &Actor,
    sticky: bool,
    stops_escalation: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET acked_at = now(), acked_by_id = $2, acked_by = $3, ack_sticky = $4,
                ack_stops_escalation = $5 WHERE id = $1",
        id,
        actor.id,
        actor.name,
        sticky,
        stops_escalation
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Nobody's again.
pub async fn unacknowledge(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET acked_at = NULL, acked_by_id = NULL, acked_by = NULL WHERE id = $1",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A severity set by hand.
pub async fn set_severity(conn: &mut PgConnection, id: i64, severity: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET own_severity = $2 WHERE id = $1",
        id,
        severity
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Tells nobody until then (Unix seconds); `None` ends that.
pub async fn suppress(conn: &mut PgConnection, id: i64, until: Option<i64>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET suppressed_until = to_timestamp($2::BIGINT) WHERE id = $1",
        id,
        until
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Its ticket at the service desk; `None` removes it.
pub async fn set_ticket(
    conn: &mut PgConnection,
    id: i64,
    ticket: Option<&str>,
    url: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET ticket = $2, ticket_url = $3 WHERE id = $1",
        id,
        ticket,
        url
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Closes an open problem by hand (the timeline entry comes with it).
pub async fn close_by_hand(
    conn: &mut PgConnection,
    id: i64,
    actor: &Actor,
    note: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET closed_at = now(), close_note = $2, closed_by_id = $3, closed_by = $4
         WHERE id = $1 AND closed_at IS NULL",
        id,
        note,
        actor.id,
        actor.name
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
