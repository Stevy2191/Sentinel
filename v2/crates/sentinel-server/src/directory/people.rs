//! One account and what the directory says about it now.

use sentinel_directory::{Entry, OutOfUse};
use sentinel_store::audit::{self, Actor, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::directory::{self as db, By, Group, Seen};
use sentinel_store::users::{self, User};
use sentinel_store::{StoreError, roles};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::accounts::valid_email;
use crate::microsoft::groups::sentinel_name;
use crate::user_groups::{self, UserGroupView};

/// Why someone cannot come in, as `users.directory_out` has it.
pub(super) fn out_word(why: OutOfUse) -> &'static str {
    match why {
        OutOfUse::Disabled => "disabled",
        OutOfUse::Expired => "expired",
    }
}

async fn changed(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    before: Option<&User>,
    after: Option<&User>,
) -> Result<(), StoreError> {
    if before == after {
        return Ok(());
    }
    let id = before.or(after).map(|u| u.id).unwrap_or_default();
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "user",
            object_id: &id.to_string(),
            action: match (before, after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before: before.map(|u| json!(u)),
            after: after.map(|u| json!(u)),
        },
    )
    .await?;
    Ok(())
}

/// The account of someone in the directory, if there is one. Someone who
/// signed in with Microsoft before keeps that account; it is one of the
/// directory from now on.
pub(crate) async fn account_of(
    conn: &mut PgConnection,
    guid: Uuid,
    sid: &str,
    actor: &Actor,
    origin: &Origin,
) -> Result<Option<i64>, StoreError> {
    let here = db::account(conn, By::Guid(guid)).await?;
    let Some(microsoft) = db::microsoft_account(conn, sid).await? else {
        return Ok(here.map(|a| a.id));
    };
    let before = users::get(conn, microsoft).await?;
    if let Some(a) = here {
        if a.used {
            // Both were in use. The one of the directory stays.
            if let Some(b) = before.as_ref().filter(|b| !b.disabled) {
                users::update_account(conn, b.id, &b.display_name, b.email.as_deref(), true).await?;
                let after = users::get(conn, b.id).await?;
                changed(conn, actor, origin, before.as_ref(), after.as_ref()).await?;
            }
            return Ok(Some(a.id));
        }
        // A sync made it and nobody has used it yet.
        let unused = users::get(conn, a.id).await?;
        db::move_user_groups(conn, a.id, microsoft).await?;
        let mine = db::memberships(conn, a.id).await?;
        users::delete(conn, a.id).await?;
        changed(conn, actor, origin, unused.as_ref(), None).await?;
        db::take_over(conn, microsoft, guid, sid, a.fresh, a.out.as_deref()).await?;
        // What their groups at Microsoft gave ends now, not at the next sync.
        db::set_memberships(conn, microsoft, &mine).await?;
        let all = db::groups(conn).await?;
        give(conn, microsoft, &all, actor, origin).await?;
    } else {
        // Whoever calls this for someone new gives them access next.
        db::take_over(conn, microsoft, guid, sid, false, None).await?;
    }
    let after = users::get(conn, microsoft).await?;
    changed(conn, actor, origin, before.as_ref(), after.as_ref()).await?;
    Ok(Some(microsoft))
}

/// The names Sentinel can know someone by, best first.
fn names(person: &Entry) -> Vec<String> {
    let mut all: Vec<String> = [Some(person.account.as_str()), person.principal.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(sentinel_name)
        .collect();
    // Nobody else can have this one.
    all.push(person.guid.to_string());
    all
}

/// The first name nobody else has; the one they have now if it still fits.
async fn free_name(
    conn: &mut PgConnection,
    person: &Entry,
    now: Option<(i64, &str)>,
) -> Result<String, StoreError> {
    let names = names(person);
    if let Some((_, name)) = now
        && names[..names.len() - 1]
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name))
    {
        return Ok(name.to_owned());
    }
    for name in &names {
        if !db::name_taken(conn, name, now.map(|(id, _)| id)).await? {
            return Ok(name.clone());
        }
    }
    Ok(person.guid.to_string())
}

/// Lets someone in who is in the groups `mine`: an account that is made if
/// need be, with the name and email of the directory, and what the groups
/// give.
pub(super) async fn bring_in(
    conn: &mut PgConnection,
    person: &Entry,
    mine: &[i64],
    all: &[Group],
    actor: &Actor,
    origin: &Origin,
) -> Result<i64, StoreError> {
    let sid = person.sid.as_str();
    let display_name: String = person
        .name
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    let known = account_of(conn, person.guid, sid, actor, origin).await?;
    let before = match known {
        Some(id) => users::get(conn, id).await?,
        None => None,
    };
    let username = free_name(conn, person, before.as_ref().map(|u| (u.id, u.username.as_str()))).await?;
    let id = match known {
        Some(id) => id,
        None => db::insert_account(conn, person.guid, sid, &username, &display_name).await?,
    };
    db::seen(
        conn,
        id,
        &Seen {
            sid,
            username: &username,
            display_name: &display_name,
            email: person.email.as_deref().filter(|e| valid_email(e)),
        },
    )
    .await?;
    let after = users::get(conn, id).await?;
    changed(conn, actor, origin, before.as_ref(), after.as_ref()).await?;
    db::set_memberships(conn, id, mine).await?;
    give(conn, id, all, actor, origin).await?;
    Ok(id)
}

/// Shuts an account out: it loses its roles, its sessions end and its API
/// tokens stop. Returns whether that is new.
pub(super) async fn put_out(
    conn: &mut PgConnection,
    user: i64,
    why: &str,
    all: &[Group],
    actor: &Actor,
    origin: &Origin,
) -> Result<bool, StoreError> {
    db::set_memberships(conn, user, &[]).await?;
    give(conn, user, all, actor, origin).await?;
    let new = db::put_out(conn, user, why).await?;
    if new {
        audit::audit(
            conn,
            actor,
            origin,
            &AuditEvent {
                action: "auth.directory_out",
                outcome: Outcome::Success,
                target: Some(("user", &user.to_string())),
                detail: json!({ "reason": out_reason(why) }),
            },
        )
        .await?;
    }
    Ok(new)
}

/// The reason in the audit log: `disabled` alone means "turned off here".
pub(super) fn out_reason(why: &str) -> String {
    match why {
        "no_group" => why.to_owned(),
        why => format!("directory_{why}"),
    }
}

/// Gives an account what its groups give now.
pub(super) async fn give(
    conn: &mut PgConnection,
    user: i64,
    all: &[Group],
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    let ids = db::memberships(conn, user).await?;
    let mine = || all.iter().filter(|g| ids.contains(&g.id));
    let user_groups: Vec<i64> = mine().filter_map(|g| g.user_group_id).collect();
    db::set_user_groups(conn, user, &user_groups).await?;
    let (role_ids, mut scope) = db::together(mine());
    let Some(before) = roles::user_access(conn, user).await? else {
        return Ok(());
    };
    if role_ids.is_empty() {
        // No sites would mean everywhere.
        scope.clone_from(&before.scope);
    }
    if before.role_ids() == role_ids && before.scope == scope {
        return Ok(());
    }
    // Nobody is signed in to a new account; its first sessions stay.
    roles::set_user_access(conn, user, &role_ids, &scope).await?;
    let Some(after) = roles::user_access(conn, user).await? else {
        return Ok(());
    };
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "user_access",
            object_id: &user.to_string(),
            action: ChangeAction::Update,
            before: Some(crate::roles::access_json(&before)),
            after: Some(crate::roles::access_json(&after)),
        },
    )
    .await?;
    Ok(())
}

/// The user groups as they are, to record afterwards who came and went.
pub(super) async fn user_groups_now(conn: &mut PgConnection) -> Result<Vec<UserGroupView>, StoreError> {
    user_groups::list(conn).await
}

/// Records the user groups whose people changed since `before`.
pub(super) async fn record_user_groups(
    conn: &mut PgConnection,
    before: &[UserGroupView],
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    let ids = |g: &UserGroupView| g.members.iter().map(|m| m.id).collect::<Vec<_>>();
    for after in user_groups::list(conn).await? {
        let Some(b) = before.iter().find(|b| b.id == after.id) else {
            continue;
        };
        if ids(b) != ids(&after) {
            audit::record_change(
                conn,
                actor,
                origin,
                &Change {
                    object_type: "user_group",
                    object_id: &after.id.to_string(),
                    action: ChangeAction::Update,
                    before: Some(user_groups::recorded(b)),
                    after: Some(user_groups::recorded(&after)),
                },
            )
            .await?;
        }
    }
    Ok(())
}
