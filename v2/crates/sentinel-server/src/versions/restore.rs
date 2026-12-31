//! Going back to a version. Every step goes through the same function as a
//! change by hand, so the same checks apply and the audit log has each one.
//!
//! What cannot be done now (a folder with hosts in it, a token that would
//! have to be entered again) is left as it is and said. One step can make
//! way for another, such as a name that is free again, so the whole is
//! repeated until nothing moves.

use std::collections::{BTreeMap, HashSet};

use sentinel_store::audit::{Actor, Origin};
use sentinel_store::{Store, StoreError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::doc::{
    ActionDoc, Captured, ChannelDoc, CredentialDoc, Doc, FolderDoc, HostGroupDoc, Item, Part, PeriodDoc,
    RuleDoc, TagGroupDoc, TextDoc, items, odd, pair,
};
use super::names::{self, Ids};
use crate::access::Scope;
use crate::alerts::actions::{self, ActionError, ActionInput};
use crate::alerts::channels::{self, ChannelError, ChannelInput};
use crate::alerts::templates::{self, TemplateError, TemplateInput};
use crate::credentials::{self, CredentialError, CredentialInput};
use crate::folders::{FolderError, FolderInput, Folders, SiteInput};
use crate::host_groups::{HostGroupError, HostGroupInput, HostGroups};
use crate::mail::Mailer;
use crate::rules::{RuleError, RuleInput, Rules};
use crate::settings::Settings;
use crate::tags::{GroupInput, TagError, Tags};
use crate::time_periods::{TimePeriodError, TimePeriodInput, TimePeriods};

/// Something that stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Kept {
    /// What it is about.
    pub part: Part,
    /// Its name; for a rule, its set and place.
    pub name: String,
    /// Why.
    pub why: String,
}

/// Why a step was not done.
enum Refused {
    /// In words; the rest goes on.
    Because(String),
    /// The database failed; nothing goes on.
    Failed(StoreError),
}

impl From<StoreError> for Refused {
    fn from(e: StoreError) -> Self {
        if e.foreign_key_violation() {
            Self::Because("It is still in use.".to_owned())
        } else if e.unique_violation().is_some() {
            Self::Because("Something else has this name.".to_owned())
        } else {
            Self::Failed(e)
        }
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Because(why)
    }
}

macro_rules! refused {
    ($($e:ident)*) => {$(
        impl From<$e> for Refused {
            fn from(e: $e) -> Self {
                match e {
                    $e::Store(e) => e.into(),
                    e => Self::Because(e.to_string()),
                }
            }
        }
    )*};
}
refused!(FolderError TagError RuleError HostGroupError TimePeriodError);

fn first(fields: &BTreeMap<String, String>) -> String {
    fields.values().next().cloned().unwrap_or_default()
}

impl From<ActionError> for Refused {
    fn from(e: ActionError) -> Self {
        match e {
            ActionError::Store(e) => e.into(),
            ActionError::Invalid(f) => Self::Because(first(&f)),
            e => Self::Because(e.to_string()),
        }
    }
}

impl From<ChannelError> for Refused {
    fn from(e: ChannelError) -> Self {
        match e {
            ChannelError::Store(e) => e.into(),
            ChannelError::Invalid(f) => Self::Because(first(&f)),
            e => Self::Because(e.to_string()),
        }
    }
}

impl From<CredentialError> for Refused {
    fn from(e: CredentialError) -> Self {
        match e {
            CredentialError::Store(e) => e.into(),
            CredentialError::Invalid(f) => Self::Because(first(&f)),
            e => Self::Because(e.to_string()),
        }
    }
}

impl From<TemplateError> for Refused {
    fn from(e: TemplateError) -> Self {
        match e {
            TemplateError::Store(e) => e.into(),
            TemplateError::Invalid(_, why) => Self::Because(why),
            e => Self::Because(e.to_string()),
        }
    }
}

type Step = Result<(), Refused>;

/// Order in which things are added and changed; removed the other way
/// round.
const PARTS: [Part; 9] = [
    Part::TimePeriod,
    Part::TagGroup,
    Part::Folder,
    Part::HostGroup,
    Part::Credential,
    Part::AlertChannel,
    Part::AlertTemplate,
    Part::Rule,
    Part::AlertAction,
];

/// Most rounds. Each one that moves something lets at most a few more
/// steps through, so a handful is plenty.
const ROUNDS: usize = 8;

pub(super) struct Restore<'a> {
    pub store: &'a Store,
    pub settings: &'a Settings,
    pub to: &'a Captured,
    pub actor: &'a Actor,
    pub origin: &'a Origin,
    /// An import: nothing is removed, and rules here stay before those that
    /// come.
    pub only_add: bool,
}

/// The configuration now, and the wanted one in the same terms.
struct State {
    now: Captured,
    want: Doc,
}

fn read<T: DeserializeOwned>(v: Value) -> Result<T, Refused> {
    serde_json::from_value(v).map_err(|e| Refused::Because(e.to_string()))
}

impl Restore<'_> {
    async fn state(&self, conn: &mut PgConnection) -> Result<State, StoreError> {
        let now = Captured::read(conn).await?;
        let want = self.to.in_terms_of(&now.ids);
        Ok(State { now, want })
    }

    /// Goes back as far as it can, inside the caller's transaction. Returns
    /// what stays different.
    pub(super) async fn run(&self, conn: &mut PgConnection) -> Result<Vec<Kept>, StoreError> {
        let mut kept = Vec::new();
        // A rule is found by what it says, and that can be said another way
        // once it is saved. So each is made once.
        let mut made = HashSet::new();
        for _ in 0..ROUNDS {
            let before = Captured::read(conn).await?.doc;
            kept = self.round(conn, &mut made).await?;
            if kept.is_empty() || Captured::read(conn).await?.doc == before {
                break;
            }
        }
        Ok(kept)
    }

    async fn round(
        &self,
        conn: &mut PgConnection,
        made: &mut HashSet<usize>,
    ) -> Result<Vec<Kept>, StoreError> {
        let mut kept = Vec::new();
        let mut s = self.state(conn).await?;
        for part in PARTS {
            let count = items(&s.want, &self.to.doc, &self.to.ids, part).len();
            for i in 0..count {
                if part == Part::Rule && made.contains(&i) {
                    continue;
                }
                let want = items(&s.want, &self.to.doc, &self.to.ids, part);
                let now = items(&s.now.doc, &s.now.doc, &s.now.ids, part);
                let found = pair(&want, &now).get(i).copied().flatten().map(|n| &now[n]);
                if found.is_some_and(|f| f.value == want[i].value) {
                    continue;
                }
                let done = self.put(conn, &s, part, i, found).await;
                if part == Part::Rule && done.is_ok() {
                    made.insert(i);
                }
                note(&mut kept, part, &want[i].name, done)?;
                s = self.state(conn).await?;
            }
            if part == Part::Rule && !self.only_add {
                self.order(conn, &s, &mut kept).await?;
            }
        }
        if self.only_add {
            return Ok(kept);
        }
        for part in PARTS.into_iter().rev() {
            let want = items(&s.want, &self.to.doc, &self.to.ids, part);
            let now = items(&s.now.doc, &s.now.doc, &s.now.ids, part);
            let wanted = pair(&want, &now);
            // From the end: folders come after the one they are in.
            for (n, x) in now.iter().enumerate().rev() {
                if x.built_in || wanted.contains(&Some(n)) {
                    continue;
                }
                let done = self.remove(conn, part, x, &s.now).await;
                note(&mut kept, part, &x.name, done)?;
            }
            s = self.state(conn).await?;
        }
        Ok(kept)
    }

    /// Adds or changes one object.
    async fn put(
        &self,
        conn: &mut PgConnection,
        s: &State,
        part: Part,
        i: usize,
        found: Option<&Item>,
    ) -> Step {
        let ids = &s.now.ids;
        let id = found.and_then(|f| f.id);
        match part {
            Part::TimePeriod => self.period(conn, ids, id, &s.want.time_periods[i]).await,
            Part::TagGroup => self.tag_group(conn, s, id, &s.want.tag_groups[i]).await,
            Part::Folder => self.folder(conn, ids, found, &s.want.folders[i]).await,
            Part::HostGroup => self.host_group(conn, ids, id, &s.want.host_groups[i]).await,
            Part::Credential => self.credential(conn, ids, id, &s.want.credentials[i]).await,
            Part::AlertChannel => self.channel(conn, id, &s.want.channels[i]).await,
            Part::AlertTemplate => self.text(conn, ids, &s.want.alert_texts[i]).await,
            Part::Rule | Part::RuleSet => match nth_rule(&s.want, i) {
                Some((set, rule)) => self.rule(conn, ids, id, set, rule).await,
                None => Ok(()),
            },
            Part::AlertAction => self.action(conn, ids, id, &s.want.actions[i]).await,
        }
    }

    async fn period(&self, conn: &mut PgConnection, ids: &Ids, id: Option<i64>, p: &PeriodDoc) -> Step {
        let outside_of = match &p.outside_of {
            Some(o) => Some(names::id_of(ids, names::TIME_PERIOD, o)?),
            None => None,
        };
        let input = TimePeriodInput {
            name: p.name.clone(),
            description: p.description.clone(),
            time_zone: p.time_zone.clone(),
            outside_of,
            hours: read(p.hours.clone())?,
            dates: read(p.dates.clone())?,
        };
        TimePeriods {
            store: self.store,
            now: 0,
        }
        .save_in(conn, id, &input, self.actor, self.origin)
        .await?;
        Ok(())
    }

    async fn tag_group(&self, conn: &mut PgConnection, s: &State, id: Option<i64>, g: &TagGroupDoc) -> Step {
        let service = Tags::new(self.store.clone());
        let then = &self.to.doc.tag_groups;
        // A choice keeps its id when its name changes.
        let known = |c: &String| {
            let group = then.iter().find(|t| {
                let i = self.to.ids.get(names::TAG_GROUP, &t.name);
                i.is_some() && i == id
            })?;
            self.to.ids.get(names::CHOICE, &format!("{}\t{c}", group.name))
        };
        let current = s
            .now
            .doc
            .tag_groups
            .iter()
            .find(|x| id.is_some() && s.now.ids.get(names::TAG_GROUP, &x.name) == id);
        let here = |c: &str| current.and_then(|x| s.now.ids.get(names::CHOICE, &format!("{}\t{c}", x.name)));
        let here_ids: Vec<(i64, String)> = current
            .into_iter()
            .flat_map(|x| &x.choices)
            .filter_map(|c| Some((here(c)?, c.clone())))
            .collect();
        let mut choices: Vec<(Option<i64>, String)> = Vec::new();
        for c in &g.choices {
            let by_id = known(c).filter(|k| here_ids.iter().any(|(h, _)| h == k));
            let by_name = here_ids
                .iter()
                .find(|(_, n)| n.to_lowercase() == c.to_lowercase())
                .map(|(h, _)| *h);
            let free = |x: &i64| !choices.iter().any(|(used, _)| *used == Some(*x));
            let pick = by_id.filter(free).or(by_name.filter(free));
            choices.push((pick, c.clone()));
        }
        let mut input = GroupInput {
            name: g.name.clone(),
            description: g.description.clone(),
            hidden: g.hidden,
            choices,
        };
        let Some(id) = id else {
            service
                .create_group_in(conn, &input, self.actor, self.origin)
                .await?;
            return Ok(());
        };
        let done = service
            .update_group_in(conn, id, &input, self.actor, self.origin)
            .await;
        let Err(e) = done else { return Ok(()) };
        // A choice made since is in use: then it stays, and the rest goes
        // back.
        let extra: Vec<(Option<i64>, String)> = here_ids
            .iter()
            .filter(|(h, n)| {
                !input
                    .choices
                    .iter()
                    .any(|(used, name)| *used == Some(*h) || name.to_lowercase() == n.to_lowercase())
            })
            .map(|(h, n)| (Some(*h), n.clone()))
            .collect();
        input.choices.extend(extra);
        let as_now = current.is_some_and(|x| {
            x.name == input.name
                && x.description == input.description
                && x.hidden == input.hidden
                && x.choices.iter().eq(input.choices.iter().map(|(_, n)| n))
        });
        if !as_now && !matches!(e, TagError::Store(_)) {
            service
                .update_group_in(conn, id, &input, self.actor, self.origin)
                .await?;
        }
        Err(e.into())
    }

    async fn folder(&self, conn: &mut PgConnection, ids: &Ids, found: Option<&Item>, f: &FolderDoc) -> Step {
        let service = Folders::new(self.store.clone());
        let input = FolderInput {
            name: f.name.clone(),
            notes: f.notes.clone(),
            site: f.site.as_ref().map(|s| SiteInput {
                address: s.address.clone(),
                latitude: s.latitude,
                longitude: s.longitude,
                networks: s.networks.clone(),
            }),
        };
        let parent = match &f.inside {
            Some(p) => Some(names::id_of(ids, names::FOLDER, p)?),
            None => None,
        };
        let was: Option<FolderDoc> = found.map(|x| read(x.value.clone())).transpose()?;
        let (id, was) = match (found.and_then(|x| x.id), was) {
            (Some(id), Some(was)) => {
                if let Some(p) = parent.filter(|_| was.inside != f.inside) {
                    service
                        .move_to_in(conn, &Scope::All, id, p, self.actor, self.origin)
                        .await?;
                }
                if (&was.name, &was.notes, &was.site) != (&f.name, &f.notes, &f.site) {
                    service
                        .update_in(conn, &Scope::All, id, &input, self.actor, self.origin)
                        .await?;
                }
                (id, was)
            }
            _ => {
                let p = parent.ok_or_else(|| "It is the top of the tree.".to_owned())?;
                let made = service
                    .create_in(conn, &Scope::All, p, &input, self.actor, self.origin)
                    .await?;
                let empty = FolderDoc {
                    settings: Map::new(),
                    tags: BTreeMap::new(),
                    ..f.clone()
                };
                (made.id, empty)
            }
        };
        // Each setting and tag by itself, so one that cannot be set does
        // not keep the others back.
        let mut wrong: Option<Refused> = None;
        for (key, value) in &f.settings {
            if was.settings.get(key) != Some(value) {
                let done = match names::setting_to_ids(key, value, ids) {
                    Ok(value) => service
                        .set_setting_in(conn, &Scope::All, id, key, &value, self.actor, self.origin)
                        .await
                        .map_err(Refused::from),
                    Err(why) => Err(Refused::Because(why)),
                };
                worst(&mut wrong, done);
            }
        }
        for key in was.settings.keys().filter(|k| !f.settings.contains_key(*k)) {
            let done = service
                .unset_setting_in(conn, &Scope::All, id, key, self.actor, self.origin)
                .await;
            worst(&mut wrong, done.map(drop).map_err(Refused::from));
        }
        let tags = Tags::new(self.store.clone());
        for (group, choice) in &f.tags {
            if was.tags.get(group) == Some(choice) {
                continue;
            }
            let found = names::id_of(ids, names::TAG_GROUP, group).and_then(|g| {
                Ok((
                    g,
                    names::id_of(ids, names::CHOICE, &format!("{group}\t{choice}"))?,
                ))
            });
            let done = match found {
                Err(why) => Err(Refused::Because(why)),
                Ok((g, c)) => tags
                    .set_folder_tag_in(conn, &Scope::All, id, g, Some(c), self.actor, self.origin)
                    .await
                    .map(drop)
                    .map_err(Refused::from),
            };
            worst(&mut wrong, done);
        }
        for group in was.tags.keys().filter(|g| !f.tags.contains_key(*g)) {
            let Some(g) = ids.get(names::TAG_GROUP, group) else {
                continue;
            };
            let done = tags
                .set_folder_tag_in(conn, &Scope::All, id, g, None, self.actor, self.origin)
                .await;
            worst(&mut wrong, done.map(drop).map_err(Refused::from));
        }
        wrong.map_or(Ok(()), Err)
    }

    async fn host_group(
        &self,
        conn: &mut PgConnection,
        ids: &Ids,
        id: Option<i64>,
        g: &HostGroupDoc,
    ) -> Step {
        let service = HostGroups::new(self.store.clone());
        let mut gone = None;
        let mut hosts = Vec::new();
        for h in &g.hosts {
            match names::id_of(ids, names::HOST, h) {
                Ok(id) => hosts.push(id),
                // Deleted hosts do not come back; the rest of the group does.
                Err(why) => gone = Some(why),
            }
        }
        let input = HostGroupInput {
            name: g.name.clone(),
            description: g.description.clone(),
            conditions: read(names::to_ids(&g.conditions, ids, false)?)?,
            hosts,
        };
        match id {
            Some(id) => {
                service
                    .update_in(conn, &Scope::All, id, &input, self.actor, self.origin)
                    .await?;
            }
            None => {
                service
                    .create_in(conn, &Scope::All, &input, self.actor, self.origin)
                    .await?;
            }
        }
        gone.map_or(Ok(()), |why| Err(Refused::Because(why)))
    }

    async fn credential(
        &self,
        conn: &mut PgConnection,
        ids: &Ids,
        id: Option<i64>,
        c: &CredentialDoc,
    ) -> Step {
        let all = |kind: &str, names: &[String]| -> Result<Vec<i64>, String> {
            names.iter().map(|n| names::id_of(ids, kind, n)).collect()
        };
        let text = |k: &str| c.settings.get(k).and_then(Value::as_str).map(str::to_owned);
        let input = CredentialInput {
            name: c.name.clone(),
            kind: c.kind.clone(),
            user: text("user"),
            auth: text("auth"),
            privacy: text("privacy"),
            sign_in: text("sign_in"),
            enable: c.settings.get("enable").and_then(Value::as_bool).unwrap_or(false),
            folders: all(names::FOLDER, &c.folders)?,
            host_groups: all(names::HOST_GROUP, &c.host_groups)?,
            ..CredentialInput::default()
        };
        match credentials::save_in(conn, self.settings, id, &input, self.actor, self.origin).await {
            // Also one that has another kind now, so it needs other secrets.
            Err(CredentialError::Invalid(_)) => Err(Refused::Because(
                "Its passwords are not kept in versions. Enter them again.".to_owned(),
            )),
            other => other.map(drop).map_err(Refused::from),
        }
    }

    async fn channel(&self, conn: &mut PgConnection, id: Option<i64>, c: &ChannelDoc) -> Step {
        let input = ChannelInput {
            kind: c.kind.clone(),
            name: c.name.clone(),
            enabled: c.enabled,
            address: c.address.clone(),
            settings: c.settings.clone(),
        };
        let done = channels::save_in(
            conn,
            self.settings,
            &Mailer::default(),
            id,
            &input,
            self.actor,
            self.origin,
        )
        .await;
        match done {
            // Its address or token was a secret, so it is not in here.
            Err(ChannelError::Invalid(_)) if id.is_none() => Err(Refused::Because(
                "Its address or token is not kept in versions. Add the channel again.".to_owned(),
            )),
            other => other.map(drop).map_err(Refused::from),
        }
    }

    async fn text(&self, conn: &mut PgConnection, ids: &Ids, t: &TextDoc) -> Step {
        let channel = match &t.channel {
            Some(c) => Some(names::id_of(ids, names::CHANNEL, c)?),
            None => None,
        };
        let input = TemplateInput {
            channel_id: channel,
            subject: t.subject.clone(),
            body: t.body.clone(),
        };
        templates::save_in(conn, &t.event, channel, Some(&input), self.actor, self.origin).await?;
        Ok(())
    }

    async fn rule(
        &self,
        conn: &mut PgConnection,
        ids: &Ids,
        id: Option<i64>,
        set: &str,
        r: &RuleDoc,
    ) -> Step {
        let service = Rules::new(self.store.clone());
        let input = RuleInput {
            conditions: read(names::to_ids(&r.conditions, ids, false)?)?,
            host_name: r.host_name.clone(),
            check_name: r.check_name.clone(),
            check_types: r.check_types.clone(),
            port_roles: r.port_roles.clone(),
            settings: r
                .settings
                .iter()
                .map(|(k, v)| Ok((k.clone(), names::setting_to_ids(k, v, ids)?)))
                .collect::<Result<_, String>>()?,
            enabled: r.enabled,
            expires_at: r.expires_at.clone(),
            note: r.note.clone(),
        };
        match id {
            Some(id) => {
                service
                    .update_in(conn, &Scope::All, id, &input, self.actor, self.origin)
                    .await?;
            }
            None => {
                service
                    .create_in(conn, &Scope::All, set, &input, self.actor, self.origin)
                    .await?;
            }
        }
        Ok(())
    }

    /// Puts the rules of every set in the order of then; those made since
    /// come last until they are removed.
    async fn order(
        &self,
        conn: &mut PgConnection,
        s: &State,
        kept: &mut Vec<Kept>,
    ) -> Result<(), StoreError> {
        let want = items(&s.want, &self.to.doc, &self.to.ids, Part::Rule);
        let now = items(&s.now.doc, &s.now.doc, &s.now.ids, Part::Rule);
        let pairs = pair(&want, &now);
        for set in s.now.doc.rules.keys() {
            let of = |x: &Item| x.value["set"] == json!(set);
            let mut places: Vec<usize> = want
                .iter()
                .zip(&pairs)
                .filter(|(x, _)| of(x))
                .filter_map(|(_, p)| *p)
                .collect();
            if places.is_sorted() {
                continue;
            }
            let rest: Vec<usize> = (0..now.len())
                .filter(|i| of(&now[*i]) && !places.contains(i))
                .collect();
            places.extend(rest);
            let ids: Vec<i64> = places.iter().filter_map(|i| now[*i].id).collect();
            let done = Rules::new(self.store.clone())
                .reorder_in(conn, &Scope::All, set, &ids, self.actor, self.origin)
                .await;
            note(kept, Part::RuleSet, set, done.map(drop).map_err(Refused::from))?;
        }
        Ok(())
    }

    async fn action(&self, conn: &mut PgConnection, ids: &Ids, id: Option<i64>, a: &ActionDoc) -> Step {
        let input = ActionInput {
            name: a.name.clone(),
            enabled: a.enabled,
            conditions: read(names::to_ids(&a.conditions, ids, false)?)?,
            combine: a.combine.clone(),
            steps: read(names::to_ids(&a.steps, ids, false)?)?,
            recovery: a.recovery,
            updates: a.updates.clone(),
        };
        actions::save_in(conn, id, &input, self.actor, self.origin).await?;
        Ok(())
    }

    /// Removes something made since.
    async fn remove(&self, conn: &mut PgConnection, part: Part, x: &Item, now: &Captured) -> Step {
        let (actor, origin) = (self.actor, self.origin);
        if part == Part::AlertTemplate {
            let t: TextDoc = read(x.value.clone())?;
            let channel = match &t.channel {
                Some(c) => Some(names::id_of(&now.ids, names::CHANNEL, c)?),
                None => None,
            };
            templates::save_in(conn, &t.event, channel, None, actor, origin).await?;
            return Ok(());
        }
        let id =
            x.id.ok_or_else(|| Refused::Failed(odd("an object without an id")))?;
        match part {
            Part::TimePeriod => {
                TimePeriods {
                    store: self.store,
                    now: 0,
                }
                .delete_in(conn, id, actor, origin)
                .await?;
            }
            Part::TagGroup => {
                Tags::new(self.store.clone())
                    .delete_group_in(conn, id, actor, origin)
                    .await?;
            }
            Part::Folder => {
                Folders::new(self.store.clone())
                    .delete_in(conn, &Scope::All, id, &[], actor, origin)
                    .await?;
            }
            Part::HostGroup => {
                HostGroups::new(self.store.clone())
                    .delete_in(conn, &Scope::All, id, actor, origin)
                    .await?;
            }
            // Its secrets could never be brought back.
            Part::Credential => {
                return Err(Refused::Because(
                    "It was added since. Delete it yourself if you do not need it.".to_owned(),
                ));
            }
            Part::AlertChannel => channels::delete_in(conn, self.settings, id, actor, origin).await?,
            Part::Rule | Part::RuleSet => {
                Rules::new(self.store.clone())
                    .delete_in(conn, &Scope::All, id, actor, origin)
                    .await?;
            }
            Part::AlertAction => actions::delete_in(conn, id, actor, origin).await?,
            Part::AlertTemplate => {}
        }
        Ok(())
    }
}

/// A rule by its place among those of all sets.
fn nth_rule(doc: &Doc, i: usize) -> Option<(&String, &RuleDoc)> {
    doc.rules
        .iter()
        .flat_map(|(set, all)| all.iter().map(move |r| (set, r)))
        .nth(i)
}

/// Remembers the first refusal; a failure wins over it.
fn worst(so_far: &mut Option<Refused>, done: Step) {
    match (&so_far, done) {
        (_, Ok(())) | (Some(Refused::Failed(_)), _) => {}
        (Some(_), Err(Refused::Because(_))) => {}
        (_, Err(e)) => *so_far = Some(e),
    }
}

fn note(kept: &mut Vec<Kept>, part: Part, name: &str, done: Step) -> Result<(), StoreError> {
    match done {
        Ok(()) => Ok(()),
        Err(Refused::Failed(e)) => Err(e),
        Err(Refused::Because(why)) => {
            kept.push(Kept {
                part,
                name: name.to_owned(),
                why,
            });
            Ok(())
        }
    }
}
