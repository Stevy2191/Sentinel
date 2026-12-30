//! Sign-in with Active Directory (migration 0130): the groups that give
//! access, the accounts that come from there, and how the sync does.
//! Developer notes: `v2/docs/dev/active-directory.md`.

use serde::Serialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::StoreError;
use crate::roles::ADMIN;

/// The unique constraint on `guid`.
pub const GROUP_TAKEN: &str = "directory_groups_guid_key";

/// A group (or one person) in the directory and what it gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    /// Id.
    pub id: i64,
    /// `objectGUID`.
    pub guid: Uuid,
    /// `group` or `person`.
    pub kind: String,
    /// Its name there.
    pub name: String,
    /// The last sync did not find it.
    pub missing: bool,
    /// The user group its people are in too.
    pub user_group_id: Option<i64>,
    /// Roles it gives.
    pub roles: Vec<i64>,
    /// Folders and sites its people are limited to; empty: everywhere.
    pub scope: Vec<i64>,
}

/// Every group, by name.
pub async fn groups(conn: &mut PgConnection) -> Result<Vec<Group>, StoreError> {
    Ok(sqlx::query_as!(
        Group,
        r#"SELECT g.id, g.guid, g.kind, g.name, g.missing, g.user_group_id,
                  coalesce((SELECT array_agg(r.role_id ORDER BY r.role_id) FROM directory_group_roles r
                            WHERE r.group_id = g.id), '{}') AS "roles!",
                  coalesce((SELECT array_agg(f.folder_id ORDER BY f.folder_id) FROM directory_group_folders f
                            WHERE f.group_id = g.id), '{}') AS "scope!"
           FROM directory_groups g ORDER BY lower(g.name), g.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How many people have an account through each group: (group, people).
pub async fn people(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(
        sqlx::query!(r#"SELECT group_id, count(*) AS "n!" FROM directory_group_members GROUP BY group_id"#)
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.group_id, r.n))
            .collect(),
    )
}

/// How many people get in through the directory.
pub async fn people_in(conn: &mut PgConnection) -> Result<i64, StoreError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT count(DISTINCT user_id) AS "n!" FROM directory_group_members"#)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Adds a group (its `id` is not used). One with the same `guid` fails with
/// a unique violation on [`GROUP_TAKEN`].
pub async fn insert_group(conn: &mut PgConnection, g: &Group) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO directory_groups (guid, kind, name, user_group_id) VALUES ($1, $2, $3, $4) RETURNING id",
        g.guid,
        g.kind,
        g.name,
        g.user_group_id
    )
    .fetch_one(&mut *conn)
    .await?;
    give(conn, id, &g.roles, &g.scope).await?;
    Ok(id)
}

/// Changes what a group gives.
pub async fn update_group(conn: &mut PgConnection, g: &Group) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE directory_groups SET user_group_id = $2 WHERE id = $1",
        g.id,
        g.user_group_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM directory_group_roles WHERE group_id = $1", g.id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM directory_group_folders WHERE group_id = $1", g.id)
        .execute(&mut *conn)
        .await?;
    give(conn, g.id, &g.roles, &g.scope).await
}

async fn give(conn: &mut PgConnection, id: i64, roles: &[i64], scope: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO directory_group_roles (group_id, role_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        roles
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO directory_group_folders (group_id, folder_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        scope
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a group.
pub async fn delete_group(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM directory_groups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Takes over what the directory calls a group; `None`: it is gone.
pub async fn seen_group(conn: &mut PgConnection, id: i64, name: Option<&str>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE directory_groups SET name = coalesce(left($2, 256), name), missing = $2::text IS NULL
         WHERE id = $1 AND (name IS DISTINCT FROM coalesce(left($2, 256), name) OR missing <> ($2::text IS NULL))",
        id,
        name
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Lets one change of groups or memberships through at a time, so that a
/// sign-in never gives what a group no longer gives.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("LOCK TABLE directory_groups IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The accounts that are in a group.
pub async fn members(conn: &mut PgConnection, group: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT user_id FROM directory_group_members WHERE group_id = $1 ORDER BY user_id",
        group
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The groups an account is in.
pub async fn memberships(conn: &mut PgConnection, user: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT group_id FROM directory_group_members WHERE user_id = $1 ORDER BY group_id",
        user
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Records the groups an account is in now.
pub async fn set_memberships(conn: &mut PgConnection, user: i64, groups: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM directory_group_members WHERE user_id = $1", user)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO directory_group_members (group_id, user_id) SELECT unnest($2::BIGINT[]), $1",
        user,
        groups
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Puts an account in these user groups and takes it out of others the
/// directory had put it in. Returns whether anything changed.
pub async fn set_user_groups(
    conn: &mut PgConnection,
    user: i64,
    user_groups: &[i64],
) -> Result<bool, StoreError> {
    let out = sqlx::query!(
        "DELETE FROM user_group_members WHERE user_id = $1 AND from_directory AND group_id <> ALL($2)",
        user,
        user_groups
    )
    .execute(&mut *conn)
    .await?;
    let added = sqlx::query!(
        "INSERT INTO user_group_members (group_id, user_id, from_directory)
         SELECT DISTINCT unnest($2::BIGINT[]), $1::bigint, true ON CONFLICT DO NOTHING",
        user,
        user_groups
    )
    .execute(&mut *conn)
    .await?;
    Ok(out.rows_affected() + added.rows_affected() > 0)
}

/// Puts an account in the user groups another one is in.
pub async fn move_user_groups(conn: &mut PgConnection, from: i64, to: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO user_group_members (group_id, user_id, from_directory)
         SELECT group_id, $2::bigint, from_directory FROM user_group_members WHERE user_id = $1
         ON CONFLICT DO NOTHING",
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What groups give together: the roles of all of them, in the sites of
/// all of them. A group without sites, or the Administrator role, means
/// everywhere.
pub fn together<'a>(groups: impl Iterator<Item = &'a Group> + Clone) -> (Vec<i64>, Vec<i64>) {
    let sorted = |ids: Vec<i64>| {
        let mut ids = ids;
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let roles = sorted(groups.clone().flat_map(|g| g.roles.iter().copied()).collect());
    if roles.contains(&ADMIN) || groups.clone().any(|g| g.scope.is_empty()) {
        return (roles, Vec::new());
    }
    (
        roles,
        sorted(groups.flat_map(|g| g.scope.iter().copied()).collect()),
    )
}

/// An account from the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Id.
    pub id: i64,
    /// `objectGUID`.
    pub guid: String,
    /// Sign-in name in Sentinel.
    pub username: String,
    /// Tenant id / object id at Microsoft, once known.
    pub microsoft_id: Option<String>,
    /// Why they cannot sign in now.
    pub out: Option<String>,
    /// The directory said within a day that they may.
    pub fresh: bool,
    /// They have signed in before.
    pub used: bool,
}

/// How to find an account.
#[derive(Debug, Clone, Copy)]
pub enum By<'a> {
    /// Its id here.
    Id(i64),
    /// `objectGUID`.
    Guid(Uuid),
    /// What Windows knows the person by.
    Sid(&'a str),
    /// Tenant id / object id at Microsoft.
    Microsoft(&'a str),
}

/// One account from the directory, locked until the transaction ends.
pub async fn account(conn: &mut PgConnection, by: By<'_>) -> Result<Option<Account>, StoreError> {
    let (id, guid, sid, microsoft) = match by {
        By::Id(id) => (Some(id), None, None, None),
        By::Guid(guid) => (None, Some(guid.to_string()), None, None),
        By::Sid(sid) => (None, None, Some(sid), None),
        By::Microsoft(m) => (None, None, None, Some(m)),
    };
    Ok(sqlx::query_as!(
        Account,
        r#"SELECT id, external_id AS "guid!", username, microsoft_id, directory_out AS out,
                  coalesce(directory_seen_at > now() - interval '24 hours', false) AS "fresh!",
                  last_sign_in_at IS NOT NULL AS "used!"
           FROM users
           WHERE source = 'ad' AND (id = $1 OR external_id = $2 OR directory_sid = $3 OR microsoft_id = $4)
           FOR UPDATE"#,
        id,
        guid,
        sid,
        microsoft
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Every account from the directory.
pub async fn accounts(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(
        sqlx::query!(r#"SELECT id, external_id AS "guid!" FROM users WHERE source = 'ad' ORDER BY id"#)
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.guid))
            .collect(),
    )
}

/// Whether another account has a sign-in name (any case).
pub async fn name_taken(
    conn: &mut PgConnection,
    username: &str,
    except: Option<i64>,
) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1)
                          AND id IS DISTINCT FROM $2) AS "taken!""#,
        username,
        except
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Makes an account for someone in the directory.
pub async fn insert_account(
    conn: &mut PgConnection,
    guid: Uuid,
    sid: &str,
    username: &str,
    display_name: &str,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO users (username, display_name, source, external_id, directory_sid)
         VALUES ($1, $2, 'ad', $3, $4) RETURNING id",
        username,
        display_name,
        guid.to_string(),
        sid
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// The account of someone who signs in with Microsoft and is this person in
/// the directory, as Microsoft said.
pub async fn microsoft_account(conn: &mut PgConnection, sid: &str) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM users WHERE source = 'entra' AND directory_sid = $1 FOR UPDATE",
        sid
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Turns a Microsoft account into one of the directory. It keeps everything
/// that is its own; what its Microsoft groups gave goes.
/// `fresh` and `out`: what the directory said about it last.
pub async fn take_over(
    conn: &mut PgConnection,
    user: i64,
    guid: Uuid,
    sid: &str,
    fresh: bool,
    out: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM microsoft_group_members WHERE user_id = $1", user)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE users SET source = 'ad', microsoft_id = external_id, external_id = $2,
                          directory_sid = $3, updated_at = now(),
                          directory_seen_at = CASE WHEN $4 THEN now() END, directory_out = $5
         WHERE id = $1 AND source = 'entra'",
        user,
        guid.to_string(),
        sid,
        fresh,
        out
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Remembers who an account is at Microsoft, and only this account.
pub async fn set_microsoft_id(conn: &mut PgConnection, user: i64, id: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET microsoft_id = NULL WHERE microsoft_id = $1 AND id <> $2",
        id,
        user
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE users SET microsoft_id = $1 WHERE id = $2 AND source = 'ad' AND microsoft_id IS DISTINCT FROM $1",
        id,
        user
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What the directory says about an account now.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// What Windows knows them by.
    pub sid: &'a str,
    /// Sign-in name.
    pub username: &'a str,
    /// Name.
    pub display_name: &'a str,
    /// Email. One that another account has is left out.
    pub email: Option<&'a str>,
}

/// Takes over names and email, and that the person may sign in.
pub async fn seen(conn: &mut PgConnection, user: i64, now: &Seen<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET directory_seen_at = now(), directory_out = NULL, directory_sid = $2,
                          username = $3, display_name = $4,
                          email = (SELECT $5::text WHERE NOT EXISTS (
                              SELECT 1 FROM users o WHERE lower(o.email) = lower($5) AND o.id <> $1))
         WHERE id = $1",
        user,
        now.sid,
        now.username,
        now.display_name,
        now.email
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Shuts an account out: `disabled`, `expired`, `gone` or `no_group`.
/// Returns whether that is new; then its sessions end.
pub async fn put_out(conn: &mut PgConnection, user: i64, why: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE users SET token_version = token_version + CASE WHEN directory_out IS NULL THEN 1 ELSE 0 END,
                          directory_out = $2, updated_at = now()
         WHERE id = $1 AND directory_out IS DISTINCT FROM $2",
        user,
        why
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// A password that is about to be tried, counted as wrong until it is known
/// to be right: many at once cannot get past the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Try {
    /// Go on. `last`: if it is wrong, the account is locked.
    Go {
        /// The last one allowed.
        last: bool,
    },
    /// The account is locked, for this many seconds.
    Locked(i64),
}

/// Counts a password before it is tried. The `limit`-th in a row locks the
/// account for `lock_seconds`; a right one clears that
/// ([`crate::users::record_sign_in`]).
pub async fn begin_try(
    conn: &mut PgConnection,
    user: i64,
    limit: i32,
    lock_seconds: i64,
) -> Result<Try, StoreError> {
    let counted = sqlx::query!(
        r#"UPDATE users SET
              failed_passwords = CASE WHEN failed_passwords + 1 >= $2 THEN 0 ELSE failed_passwords + 1 END,
              locked_until = CASE WHEN failed_passwords + 1 >= $2
                                  THEN now() + make_interval(secs => $3::bigint::double precision) END
           WHERE id = $1 AND (locked_until IS NULL OR locked_until <= now())
           RETURNING locked_until IS NOT NULL AS "last!""#,
        user,
        limit,
        lock_seconds
    )
    .fetch_optional(&mut *conn)
    .await?;
    match counted {
        Some(c) => Ok(Try::Go { last: c.last }),
        None => Ok(Try::Locked(
            crate::users::locked_for_seconds(conn, user).await?.unwrap_or(0),
        )),
    }
}

/// Takes a try back, when the directory did not answer.
pub async fn undo_try(conn: &mut PgConnection, user: i64, last: bool, limit: i32) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET failed_passwords = CASE WHEN $2 THEN $3 ELSE greatest(failed_passwords - 1, 0) END,
                          locked_until = CASE WHEN $2 THEN NULL ELSE locked_until END
         WHERE id = $1",
        user,
        last,
        limit - 1
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// How the sync does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sync {
    /// When one last worked (RFC 3339, UTC).
    pub at: Option<String>,
    /// Why the newest one did not.
    pub error: Option<String>,
    /// For how many minutes they do not.
    pub failing_minutes: Option<i64>,
}

/// How the sync does.
pub async fn sync(conn: &mut PgConnection) -> Result<Sync, StoreError> {
    Ok(sqlx::query_as!(
        Sync,
        r#"SELECT to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS at, error,
                  floor(extract(epoch FROM now() - failing_at) / 60)::bigint AS failing_minutes
           FROM directory_sync"#
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Records how a sync went. Returns whether it failed for the first time.
pub async fn record_sync(conn: &mut PgConnection, error: Option<&str>) -> Result<bool, StoreError> {
    let was = sqlx::query_scalar!(r#"SELECT error IS NOT NULL AS "was!" FROM directory_sync FOR UPDATE"#)
        .fetch_one(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE directory_sync SET at = CASE WHEN $1::text IS NULL THEN now() ELSE at END, error = left($1, 1000),
                failing_at = CASE WHEN $1::text IS NOT NULL THEN coalesce(failing_at, now()) END",
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(error.is_some() && !was)
}

/// Who an account is at Microsoft, when it can sign in there.
pub async fn microsoft_id(conn: &mut PgConnection, user: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT CASE source WHEN 'entra' THEN external_id ELSE microsoft_id END FROM users WHERE id = $1",
        user
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(roles: &[i64], scope: &[i64]) -> Group {
        Group {
            id: 1,
            guid: Uuid::nil(),
            kind: "group".to_owned(),
            name: String::new(),
            missing: false,
            user_group_id: None,
            roles: roles.to_vec(),
            scope: scope.to_vec(),
        }
    }

    #[test]
    fn groups_together() {
        let (a, b) = (group(&[3], &[7, 5]), group(&[2, 3], &[5]));
        assert_eq!(together([&a, &b].into_iter()), (vec![2, 3], vec![5, 7]));
        let everywhere = group(&[2], &[]);
        assert_eq!(together([&a, &everywhere].into_iter()), (vec![2, 3], vec![]));
        let admin = group(&[1], &[]);
        assert_eq!(together([&a, &admin].into_iter()), (vec![1, 3], vec![]));
        assert_eq!(together(std::iter::empty()), (vec![], vec![]));
    }
}
