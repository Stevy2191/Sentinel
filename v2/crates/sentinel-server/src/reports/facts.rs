//! Reads what a report is made from.

use std::collections::{BTreeSet, HashMap};

use sentinel_store::graphs::{self, Find, Value};
use sentinel_store::metrics::{self, Resolution};
use sentinel_store::reports::{self as store, Counted, Incident};
use sentinel_store::{StoreError, roles, uptime};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::incident::{self, Chart, value_name};
use super::period;
use super::setup::{Covers, severities};
use super::time::{Clock, Span};
use super::{Basis, ReportError};
use crate::host_groups::HostGroups;

/// Hosts whose values an incident's chart can show.
const CHART_HOSTS: usize = 10;

/// A value that a chart can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ReportValue)]
pub struct Choice {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
}

/// The folders and hosts that count; `None`: all of them.
type Reach = (Option<Vec<i64>>, Option<Vec<i64>>);

async fn reach(conn: &mut PgConnection, c: &Covers) -> Result<Reach, ReportError> {
    // What is chosen but gone matches nothing, rather than everything.
    let scope = if c.folders.is_empty() {
        None
    } else {
        Some(roles::subtree_ids(conn, &c.folders).await?)
    };
    let mut hosts: Option<BTreeSet<i64>> = None;
    if !c.groups.is_empty() {
        let members = HostGroups::membership(conn)
            .await
            .map_err(ReportError::internal)?;
        hosts = Some(
            c.groups
                .iter()
                .filter_map(|g| members.get(g))
                .flatten()
                .copied()
                .collect(),
        );
    }
    if !c.tags.is_empty() {
        let choices: Vec<i64> = c.tags.iter().map(|t| t.1).collect();
        let tagged = crate::tags::hosts_with(conn, &choices)
            .await
            .map_err(ReportError::internal)?;
        let tagged: BTreeSet<i64> = tagged.into_iter().collect();
        hosts = Some(match hosts {
            Some(h) => h.intersection(&tagged).copied().collect(),
            None => tagged,
        });
    }
    Ok((scope, hosts.map(|h| h.into_iter().collect())))
}

/// Where a report looks, in words.
pub async fn places(conn: &mut PgConnection, c: &Covers) -> Result<String, StoreError> {
    let choices: Vec<i64> = c.tags.iter().map(|t| t.1).collect();
    let chosen = c.folders.len() + c.groups.len() + choices.len();
    if chosen == 0 {
        return Ok("all sites".to_owned());
    }
    let names = store::names(conn, &c.folders, &c.groups, &choices).await?;
    Ok(match names.as_slice() {
        [] => "nothing".to_owned(),
        [one, two, three, rest @ ..] if !rest.is_empty() => {
            format!("{one}, {two}, {three} and {} more", rest.len())
        }
        all => all.join(", "),
    })
}

async fn kinds(conn: &mut PgConnection) -> Result<HashMap<i64, String>, ReportError> {
    let k = crate::tags::kinds(conn).await.map_err(ReportError::internal)?;
    Ok(k.hosts.into_iter().zip(k.names).collect())
}

/// Everything a report about a period needs, and no more.
pub async fn period(
    conn: &mut PgConnection,
    basis: &Basis,
    span: &Span,
    clock: &Clock,
    now: i64,
) -> Result<period::Facts, ReportError> {
    let has = |kind: &str| basis.parts.iter().find(|p| p.on && p.kind == kind);
    let c = &basis.covers;
    let (scope, hosts) = reach(conn, c).await?;
    let (from, until) = clock.bounds(span);
    let trend = has("trend").map_or(0, |p| i32::from(p.most.unwrap_or(24).min(24)) - 1);
    let severities = severities(&c.severity);
    let counted = Counted {
        scope: scope.as_deref(),
        hosts: hosts.as_deref(),
        ids: None,
        severities: Some(&severities),
        from: clock.start(span.before(trend.max(1)).from),
        to: until,
        outside: c.outside,
        downtime: c.downtime,
    };
    let mut incidents = store::incidents(conn, &counted).await?;
    let least = i64::from(c.minutes) * 60;
    incidents.retain(|i| i.to.unwrap_or(now) - i.from >= least && (i.down || !c.only_down));

    let mut f = period::Facts {
        now,
        places: places(conn, c).await?,
        ..period::Facts::default()
    };
    if has("by_category").is_some() {
        f.kinds = kinds(conn).await?;
    }
    if has("incidents").is_some() {
        let ids: Vec<i64> = incidents
            .iter()
            .filter(|i| i.service.is_empty() && i.to.is_none_or(|t| t > from))
            .map(|i| i.id)
            .collect();
        for cut in store::cut_off(conn, &ids).await? {
            *f.cut_off.entry(cut.problem_id).or_default() += 1;
        }
    }
    if has("availability").is_some() {
        f.watch = uptime::between(conn, scope.as_deref(), hosts.as_deref(), from, until).await?;
    }
    if has("downtimes").is_some() {
        f.planned = store::planned(conn, scope.as_deref(), hosts.as_deref(), from, until).await?;
    }
    if has("follow_ups").is_some() {
        let all = store::follow_ups(conn, None, None).await?;
        f.follow_ups = all
            .into_iter()
            .filter(|f| match (&scope, &f.folders) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(s), Some(of)) => of.iter().all(|x| s.contains(x)),
            })
            .collect();
    }
    f.since = store::since(conn).await?.unwrap_or(now);
    f.incidents = incidents;
    Ok(f)
}

/// An incident's facts, and what about it can be chosen.
pub struct Found {
    /// The facts.
    pub facts: incident::Facts,
    /// Every folder that something in it is in.
    pub folders: Vec<i64>,
    /// Values its chart can show.
    pub values: Vec<Choice>,
}

/// Everything a report about an incident needs.
pub async fn incident(
    conn: &mut PgConnection,
    basis: &Basis,
    problems: &[i64],
    report: i64,
    now: i64,
) -> Result<Found, ReportError> {
    let counted = Counted {
        ids: Some(problems),
        to: now + 1,
        outside: true,
        downtime: true,
        ..Counted::default()
    };
    let list = store::incidents(conn, &counted).await?;
    let mut cut_off = store::cut_off(conn, problems).await?;
    // Whoever made it saw no more than this.
    if let Some(roots) = &basis.within {
        let seen = roles::subtree_ids(conn, roots).await?;
        cut_off.retain(|c| seen.contains(&c.folder_id));
    }
    let folders: BTreeSet<i64> = list
        .iter()
        .map(|p| p.folder_id)
        .chain(cut_off.iter().map(|c| c.folder_id))
        .collect();
    let ids: Vec<i64> = cut_off.iter().map(|c| c.host_id).collect();
    let mut facts = incident::Facts {
        now,
        sites: store::sites_of(conn, &ids).await?.into_iter().collect(),
        entries: store::entries(conn, problems).await?,
        told: store::told(conn, problems).await?,
        follow_ups: store::follow_ups(conn, Some(report), None).await?,
        problems: list,
        ..incident::Facts::default()
    };
    if !cut_off.is_empty() {
        facts.kinds = kinds(conn).await?;
    }
    facts.cut_off = cut_off;
    let values = values(conn, &facts.problems).await?;
    if let Some(part) = basis.parts.iter().find(|p| p.kind == "chart") {
        facts.chart = chart(conn, &facts, part.value, &values).await?;
    }
    let several = facts
        .problems
        .iter()
        .map(|p| p.host_id)
        .collect::<BTreeSet<_>>()
        .len()
        > 1;
    Ok(Found {
        facts,
        folders: folders.into_iter().collect(),
        values: values
            .into_iter()
            .map(|v| {
                let name = value_name(&v.service, &v.metric, &v.instance);
                Choice {
                    id: v.id,
                    name: if several {
                        format!("{}: {name}", v.host)
                    } else {
                        name
                    },
                }
            })
            .collect(),
    })
}

async fn values(conn: &mut PgConnection, problems: &[Incident]) -> Result<Vec<Value>, StoreError> {
    let hosts: BTreeSet<i64> = problems.iter().map(|p| p.host_id).collect();
    let mut out = Vec::new();
    for host in hosts.into_iter().take(CHART_HOSTS) {
        let find = Find {
            host: Some(host),
            limit: 500,
            ..Find::default()
        };
        out.extend(graphs::values(conn, &find).await?);
    }
    Ok(out)
}

/// How well a value shows what was wrong; 0: not at all.
fn fits(v: &Value, p: &Incident) -> u8 {
    if v.host_id != p.host_id {
        return 0;
    }
    let port = v.metric == "port.in" && !v.instance.is_empty() && p.service.contains(&v.instance);
    let own = !p.service.is_empty() && v.service == p.service;
    if port {
        4
    } else if own && !v.unit.is_empty() {
        3
    } else if own {
        2
    } else {
        u8::from(v.metric == "rtt_avg")
    }
}

/// The chosen value around the incident, or the one that shows it best.
async fn chart(
    conn: &mut PgConnection,
    f: &incident::Facts,
    chosen: Option<i64>,
    values: &[Value],
) -> Result<Option<Chart>, StoreError> {
    let (began, over) = incident::bounds(f);
    let around = (over - began).clamp(1_800, 21_600);
    let (from, to) = (began - around, (over + around).min(f.now));
    let mut picks: Vec<(u8, &Value)> = match values.iter().find(|v| Some(v.id) == chosen) {
        Some(v) => vec![(1, v)],
        None => values
            .iter()
            .filter_map(|v| {
                let score = f.problems.iter().map(|p| fits(v, p)).max()?;
                (score > 0).then_some((score, v))
            })
            .collect(),
    };
    picks.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    for (_, v) in picks.into_iter().take(6) {
        let points = metrics::read(conn, v.id, from, to, Resolution::for_span(to - from)).await?;
        // Raw values live 30 days; averages of five minutes last longer.
        let points = if points.is_empty() {
            metrics::read(conn, v.id, from, to, Resolution::FiveMinutes).await?
        } else {
            points
        };
        if points.len() > 2 {
            return Ok(Some(Chart {
                name: format!("{}, {}", value_name(&v.service, &v.metric, &v.instance), v.host),
                unit: v.unit.clone(),
                from,
                to,
                points: points.into_iter().map(|p| (p.at, p.avg)).collect(),
            }));
        }
    }
    Ok(None)
}
