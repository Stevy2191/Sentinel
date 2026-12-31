//! What people changed on a network map by hand (migrations 0101 and 0104). What it
//! means is decided in `sentinel_server::maps::hand`. Developer notes:
//! `v2/docs/dev/network-map.md`.

use serde_json::Value;
use sqlx::PgConnection;
use sqlx::types::Json;

use crate::StoreError;

/// One thing that is as somebody wanted it.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Its id.
    pub id: i64,
    /// `move`, `name`, `center`, `hide`, `note`, `zone` or `link`.
    pub kind: String,
    /// What was moved, named or hidden, or one end of a link.
    pub host_id: Option<i64>,
    /// The other end of a link.
    pub other_id: Option<i64>,
    /// A site with another name, or the one in the middle.
    pub site_id: Option<i64>,
    /// A link that is hidden, or the cable that was drawn.
    pub link_id: Option<i64>,
    /// It is a cable that somebody drew.
    pub cable: bool,
    /// The name, the note, or what a link is.
    pub words: String,
    /// Where it is.
    pub spot: Option<Json<Value>>,
    /// The service that gives a link its color.
    pub service_id: Option<i64>,
    /// Who did it.
    pub by: String,
    /// When (Unix seconds).
    pub at: i64,
}

/// Everything that was changed on the map of a folder, in this order.
pub async fn list(conn: &mut PgConnection, folder: i64) -> Result<Vec<Change>, StoreError> {
    Ok(sqlx::query_as!(
        Change,
        r#"SELECT id, kind, host_id, other_id, site_id, link_id, kind = 'link' AND link_id IS NOT NULL AS "cable!",
                  words, spot AS "spot: Json<Value>", service_id,
                  changed_by AS "by", extract(epoch FROM changed_at)::BIGINT AS "at!"
           FROM map_changes WHERE folder_id = $1 ORDER BY id"#,
        folder
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Keeps a new one. Its own id and time do not count.
pub async fn add(conn: &mut PgConnection, folder: i64, c: &Change) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO map_changes (folder_id, kind, host_id, other_id, site_id, link_id, words, spot, service_id,
                                  changed_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        folder,
        c.kind,
        c.host_id,
        c.other_id,
        c.site_id,
        c.link_id,
        c.words,
        c.spot.as_ref().map(|s| &s.0),
        c.service_id,
        c.by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes some back.
pub async fn remove(conn: &mut PgConnection, folder: i64, ids: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM map_changes WHERE folder_id = $1 AND id = ANY($2)",
        folder,
        ids
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// How often somebody saved, and who did last and when (Unix seconds).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Revision {
    /// How often.
    pub n: i64,
    /// Who and when.
    pub last: Option<(String, i64)>,
}

/// The revision of a map.
pub async fn revision(conn: &mut PgConnection, folder: i64) -> Result<Revision, StoreError> {
    let row = sqlx::query!(
        r#"SELECT n, changed_by, extract(epoch FROM changed_at)::BIGINT AS "at!" FROM map_revisions
           WHERE folder_id = $1"#,
        folder
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map_or_else(Revision::default, |r| Revision {
        n: r.n,
        last: Some((r.changed_by, r.at)),
    }))
}

/// Somebody saved.
pub async fn saved(conn: &mut PgConnection, folder: i64, by: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO map_revisions (folder_id, n, changed_by) VALUES ($1, 1, $2)
         ON CONFLICT (folder_id) DO UPDATE SET n = map_revisions.n + 1, changed_by = EXCLUDED.changed_by,
                                               changed_at = now()",
        folder,
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The state of a service that gives a link its color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    /// The service.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// The host it is on.
    pub host_id: i64,
    /// `ok`, `warning`, `critical`, `unknown`, `pending`, or `off`.
    pub state: String,
}

/// These services, as they are now.
pub async fn followed(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<Followed>, StoreError> {
    Ok(sqlx::query_as!(
        Followed,
        r#"SELECT s.id, s.name, s.host_id,
                  CASE WHEN s.state <> 'enabled' OR h.state <> 'enabled' THEN 'off'
                       ELSE lower(coalesce(cs.state, 'PENDING')) END AS "state!"
           FROM services s JOIN hosts h ON h.id = s.host_id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           WHERE s.id = ANY($1) ORDER BY s.id"#,
        ids
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A cable that a person draws. Returns its id. What is not certain
/// ([`crate::links_between::Link::gives_way`]) for these two devices or ports
/// goes. The caller holds
/// [`crate::links_between::lock`].
pub async fn draw_cable(
    conn: &mut PgConnection,
    from: (i64, Option<i64>),
    to: (i64, Option<i64>),
) -> Result<i64, StoreError> {
    let (a, b) = if from.0 < to.0 { (from, to) } else { (to, from) };
    sqlx::query!(
        "DELETE FROM links WHERE (basis = 'worked_out' OR (basis = 'one_end' AND sources = '{cdp}')) AND NOT by_person
           AND ((a_host_id = $1 AND b_host_id = $2) OR a_port_id IN ($3, $4) OR b_port_id IN ($3, $4))",
        a.0,
        b.0,
        a.1,
        b.1
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        "INSERT INTO links (a_host_id, a_port_id, b_host_id, b_port_id, basis, sources, by_person, first_seen)
         VALUES ($1, $2, $3, $4, 'person', ARRAY['person'], true, now()) RETURNING id",
        a.0,
        a.1,
        b.0,
        b.1
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Takes drawn cables back. One that devices speak of as well stays, as
/// theirs.
pub async fn undraw_cables(conn: &mut PgConnection, ids: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE links SET by_person = false, sources = array_remove(sources, 'person'),
                basis = CASE WHEN basis = 'person' THEN 'one_end' ELSE basis END
         WHERE id = ANY($1) AND by_person AND sources <> ARRAY['person']",
        ids
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM links WHERE id = ANY($1) AND by_person", ids)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
