//! Redundancy groups (phase 3, F2): whether what backs each other up is all
//! there, and one problem for a site that is cut off. Each group has a check
//! on the device of its first member. Developer notes:
//! `v2/docs/dev/redundancy.md`; user-facing: `v2/help/redundancy.md`.

mod route;

use std::collections::BTreeMap;
use std::time::Duration;

use sentinel_state::{ServiceState, Severity};
use sentinel_store::redundancy::{self as store, Group, Member, Thing};
use sentinel_store::{Store, StoreError, services};
use serde_json::json;
use sqlx::PgConnection;

use crate::ingest::{GroupResult, Judge, parse_severity};
use crate::services::remove_in;

pub use route::{may_trace, save_way};

/// How often every group is looked at. It costs one query: the devices were
/// asked already.
const EVERY: Duration = Duration::from_secs(15);

/// The kind of a group's check, as stored.
pub const KIND: &str = "group";

/// How a member is: `up`, `down`, `off` (turned off on purpose) or
/// `unknown`.
pub fn member_state(m: &Member) -> &'static str {
    let down = matches!(m.device_state.as_deref(), Some("DOWN" | "UNREACHABLE"));
    if m.device_id.is_none() || !m.device_enabled {
        return "unknown";
    }
    if down {
        return "down";
    }
    if let Thing::Host(_) = m.thing {
        return if m.device_state.as_deref() == Some("UP") {
            "up"
        } else {
            "unknown"
        };
    }
    let answers = matches!(m.answers.as_deref(), Some("OK" | "WARNING"));
    if !answers || m.gone {
        return "unknown";
    }
    match (m.admin_status.as_deref(), m.oper_status.as_deref()) {
        (Some("down"), _) => "off",
        (_, Some("up" | "dormant")) => "up",
        (_, Some("down" | "lower_layer_down" | "not_present")) => "down",
        _ => "unknown",
    }
}

/// What a group is, from its members.
#[derive(Debug, PartialEq, Eq)]
pub struct Verdict {
    /// `ok`, `one_down`, `on_backup` or `all_down`.
    pub state: &'static str,
    /// In words.
    pub text: String,
}

fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

/// Nothing that matters is down, but the traffic goes over a backup: the
/// default route goes out there, and not of a primary that is up.
pub fn over_backup(members: &[Member]) -> Option<String> {
    let up = |backup: bool, way_out: bool| -> Vec<&str> {
        let is = |m: &&Member| {
            member_state(m) == "up" && (m.used_for == "backup") == backup && m.way_out == way_out
        };
        members.iter().filter(is).map(|m| m.name.as_str()).collect()
    };
    let (used, idle) = (up(true, true), up(false, false));
    if used.is_empty() || idle.is_empty() || !up(false, true).is_empty() {
        return None;
    }
    let is = if idle.len() == 1 { "is" } else { "are" };
    Some(format!(
        "Running on the backup, {}, though {} {is} up.",
        and(&used),
        and(&idle)
    ))
}

/// Judges a group. `None` when too little is known.
pub fn verdict(members: &[Member], cuts_off: Option<&str>) -> Option<Verdict> {
    let named = |which: &dyn Fn(&Member, &str) -> bool| -> Vec<&str> {
        let fits = members.iter().filter(|m| which(m, member_state(m)));
        fits.map(|m| m.name.as_str()).collect()
    };
    let backup = |m: &Member| m.used_for == "backup";
    let down = named(&|_, s| matches!(s, "down" | "off"));
    let up = named(&|_, s| s == "up");
    let is = |names: &[&str]| if names.len() == 1 { "is" } else { "are" };
    let gone = format!("{} {} down", and(&down), is(&down));
    if members.is_empty() {
        return None;
    }
    if down.len() == members.len() {
        let text = match cuts_off {
            Some(site) => format!("{site} is unreachable: {gone}."),
            None => format!("{gone}. Nothing is left that works."),
        };
        return Some(Verdict {
            state: "all_down",
            text,
        });
    }
    if up.is_empty() {
        return None;
    }
    let primary_up = named(&|m, s| s == "up" && !backup(m));
    let primary_down = members
        .iter()
        .any(|m| !backup(m) && matches!(member_state(m), "down" | "off"));
    let primaries = members.iter().any(|m| !backup(m));
    let using = if primary_up.is_empty() { &up } else { &primary_up };
    Some(if primaries && primary_up.is_empty() && primary_down {
        Verdict {
            state: "on_backup",
            text: format!("Running on the backup, {}: {gone}.", and(using)),
        }
    } else if let Some(text) = over_backup(members) {
        Verdict {
            state: "on_backup",
            text,
        }
    } else if down.is_empty() {
        Verdict {
            state: "ok",
            text: format!("All up, using {}.", and(using)),
        }
    } else {
        let next = if up.len() == 1 {
            format!("Only {} is left.", and(&up))
        } else {
            format!("{} still work.", and(&up))
        };
        Verdict {
            state: "one_down",
            text: format!("{gone}. {next}"),
        }
    })
}

/// The severity of a state; `None`: nobody is told.
fn severity(g: &Group, state: &str) -> Option<Severity> {
    let word = match state {
        "one_down" => g.fields.one_down.as_deref(),
        "on_backup" => g.fields.on_backup.as_deref(),
        "all_down" => Some(g.fields.all_down.as_str()),
        _ => None,
    };
    word.map(parse_severity)
}

/// Looks at every group, or one, and judges its check.
pub async fn look(store_: &Store, judge: &mut Judge, only: Option<i64>, now: i64) -> Result<(), StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let groups = store::list(&mut conn, None, only).await?;
    if groups.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = groups.iter().map(|g| g.id).collect();
    let mut members: BTreeMap<i64, Vec<Member>> = BTreeMap::new();
    for m in store::members(&mut conn, &ids).await? {
        members.entry(m.group_id).or_default().push(m);
    }
    drop(conn);
    for g in groups {
        let all = members.remove(&g.id).unwrap_or_default();
        let verdict = verdict(&all, g.cuts_off_name.as_deref());
        let severity = verdict.as_ref().and_then(|v| severity(&g, v.state));
        let states: Vec<(Thing, &str)> = all.iter().map(|m| (m.thing, member_state(m))).collect();
        let result = GroupResult {
            group: g.id,
            check: g.check_host.zip(g.check_name.as_deref()),
            at: now,
            state: verdict.as_ref().map(|v| v.state),
            verdict: match (&verdict, severity) {
                (Some(v), Some(_)) if v.state == "all_down" => ServiceState::Critical,
                (Some(_), Some(_)) => ServiceState::Warning,
                _ => ServiceState::Ok,
            },
            severity,
            output: verdict.map(|v| v.text).unwrap_or_default(),
            // Those that are not asked, such as paused ones, do not count.
            read_at: all
                .iter()
                .filter(|m| m.device_enabled)
                .filter_map(|m| m.asked_at)
                .min(),
            members: &states,
        };
        if let Err(e) = judge.group(store_, &result).await {
            tracing::warn!(group = g.id, error = %e, "judging a redundancy group failed");
        }
    }
    Ok(())
}

/// Where the check of a group goes: the device of the first primary member
/// that has one.
pub fn home(members: &[Member]) -> Option<i64> {
    let backup = |m: &&Member| m.used_for == "backup";
    let first = members.iter().filter(|m| !backup(m));
    let then = members.iter().filter(backup);
    let mut all = first.chain(then).filter(|m| m.device_id.is_some());
    let any = all.clone().next();
    all.find(|m| m.device_enabled).or(any)?.device_id
}

/// Gives a group its check, moves it when its device is no longer part of
/// the group, and renames it. Fails with a unique violation when the host has
/// another check of that name.
pub async fn settle_check(conn: &mut PgConnection, group: i64, members: &[Member]) -> Result<(), StoreError> {
    let Some(g) = store::list(&mut *conn, None, Some(group))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    let name = &g.fields.name;
    if let Some(((id, host), was)) = g.service_id.zip(g.check_host).zip(g.check_name) {
        if members.iter().any(|m| m.device_id == Some(host)) {
            if was != *name {
                services::update(&mut *conn, id, name, &json!({ "group": group })).await?;
                services::rename_history(&mut *conn, host, &was, name).await?;
            }
            return Ok(());
        }
        remove_in(&mut *conn, id, host, &was, "The check moved to another device").await?;
    }
    let id = match home(members) {
        Some(host) => {
            let params = json!({ "group": group });
            Some(services::insert(&mut *conn, host, name, KIND, &params).await?)
        }
        None => None,
    };
    store::set_service(&mut *conn, group, id).await
}

/// Puts right what deleted hosts and sites left behind: checks of groups that
/// are no more, and groups without a check.
async fn tidy(store_: &Store) -> Result<(), StoreError> {
    let mut tx = store_.pool().begin().await?;
    for (id, host, name) in store::left_over(&mut tx).await? {
        remove_in(&mut tx, id, host, &name, "The redundancy group was deleted").await?;
    }
    tx.commit().await?;
    let mut conn = store_.pool().acquire().await?;
    let without = store::list(&mut conn, None, None).await?;
    drop(conn);
    for g in without.iter().filter(|g| g.service_id.is_none()) {
        let mut tx = store_.pool().begin().await?;
        let members = store::members(&mut tx, &[g.id]).await?;
        match settle_check(&mut tx, g.id, &members).await {
            Ok(()) => tx.commit().await?,
            // The next host has a check of that name: it waits for a person.
            Err(e) if e.unique_violation().is_some() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One round: [`look`] at all of them, after putting right what is left over.
pub async fn tick(store_: &Store, judge: &mut Judge, now: i64) -> Result<(), StoreError> {
    tidy(store_).await?;
    look(store_, judge, None, now).await
}

/// Runs [`tick`] every 15 seconds, and traces the ways beside it.
pub fn spawn(store_: Store) {
    route::spawn(store_.clone());
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut judge = Judge::default();
        loop {
            every.tick().await;
            if let Err(e) = tick(&store_, &mut judge, crate::health::now()).await {
                tracing::warn!(error = %e, "looking at redundancy groups failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, backup: bool, oper: &str) -> Member {
        Member {
            group_id: 1,
            thing: Thing::Port(1),
            used_for: if backup { "backup" } else { "primary" }.to_owned(),
            name: name.to_owned(),
            port_id: Some(1),
            device_id: Some(1),
            folder_id: Some(1),
            device_enabled: true,
            device_state: Some("UP".to_owned()),
            answers: Some("OK".to_owned()),
            asked_at: Some(1),
            admin_status: Some("up".to_owned()),
            oper_status: Some(oper.to_owned()),
            gone: false,
            way_out: false,
            on_route: false,
        }
    }

    #[test]
    fn the_way_out_says_what_is_used() {
        let mut all = vec![member("Fiber", false, "up"), member("Radio", true, "up")];
        all[1].way_out = true;
        let said = verdict(&all, None).map(|v| (v.state, v.text));
        let want = "Running on the backup, Radio, though Fiber is up.".to_owned();
        assert_eq!(said, Some(("on_backup", want)));
        all[0].way_out = true;
        assert_eq!(verdict(&all, None).map(|v| v.state), Some("ok"));
    }

    #[test]
    fn a_group_is_what_its_members_are() {
        let of = |all: &[(&str, bool, &str)], site: Option<&str>| {
            let all: Vec<Member> = all.iter().map(|(n, b, s)| member(n, *b, s)).collect();
            verdict(&all, site).map(|v| (v.state, v.text))
        };
        let is = |state: &'static str, text: &str| Some((state, text.to_owned()));
        let two = |a, b| [("Fiber", false, a), ("Radio", true, b)];
        assert_eq!(of(&two("up", "up"), None), is("ok", "All up, using Fiber."));
        assert_eq!(
            of(&two("down", "up"), None),
            is("on_backup", "Running on the backup, Radio: Fiber is down.")
        );
        assert_eq!(
            of(&two("up", "down"), None),
            is("one_down", "Radio is down. Only Fiber is left.")
        );
        assert_eq!(
            of(&two("down", "down"), Some("Annex")),
            is("all_down", "Annex is unreachable: Fiber and Radio are down.")
        );
        // Two that share the work, without a backup.
        let pair = [("A", false, "up"), ("B", false, "down"), ("C", false, "up")];
        assert_eq!(of(&pair, None), is("one_down", "B is down. A and C still work."));
        // Nobody knows of the one that is left.
        assert_eq!(of(&two("down", "unknown"), None), None);
        assert_eq!(of(&two("up", "unknown"), None), is("ok", "All up, using Fiber."));
        assert_eq!(of(&[], None), None);
    }

    #[test]
    fn a_member_is_what_its_device_says() {
        let port = member("A", false, "up");
        let with = |change: &dyn Fn(&mut Member)| {
            let mut m = port.clone();
            change(&mut m);
            member_state(&m)
        };
        assert_eq!(member_state(&port), "up");
        assert_eq!(with(&|m| m.device_state = Some("DOWN".to_owned())), "down");
        assert_eq!(with(&|m| m.answers = Some("CRITICAL".to_owned())), "unknown");
        assert_eq!(with(&|m| m.admin_status = Some("down".to_owned())), "off");
        assert_eq!(with(&|m| m.gone = true), "unknown");
        assert_eq!(with(&|m| m.device_enabled = false), "unknown");
        let host = |state: Option<&str>| {
            with(&|m| {
                m.thing = Thing::Host(1);
                m.answers = None;
                m.device_state = state.map(str::to_owned);
            })
        };
        assert_eq!(
            [host(Some("UP")), host(Some("UNREACHABLE")), host(None)],
            ["up", "down", "unknown"]
        );
    }
}
