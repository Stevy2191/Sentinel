//! Bulk edit with preview (task C6): change the folder, tags, labels and
//! settings overridden on many hosts at once. A preview runs the whole
//! edit in a transaction that is rolled back, so it shows exactly what
//! applying would do, inherited values included (a host moved to another
//! folder picks up that folder's tags and settings). Applying runs the
//! same edit again and refuses when the result no longer matches the
//! preview the person saw. Developer notes: `v2/docs/dev/bulk-edit.md`;
//! user-facing: `v2/help/bulk-edit-and-clone.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_store::audit::{self, Actor, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::{Store, StoreError, folders, hosts, labels, tags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::access::{Access, Permission};
use crate::folders::FolderError;
use crate::folders::resolve::Source;
use crate::host_groups::{HostGroupError, HostGroups};
use crate::labels::{MAX_LABELS, check_label};
use crate::tags::{TagError, TagSource, Tags};

/// Most hosts in one bulk edit.
pub const MAX_HOSTS: usize = 1000;

/// A tag to set on every host (`choice_id`), or the host's own tag to
/// clear so it inherits again (`choice_id` null).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagChange {
    /// The tag group.
    pub group_id: i64,
    /// The choice; null clears the host's own tag.
    pub choice_id: Option<i64>,
}

/// A label to set on every host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LabelChange {
    /// Key.
    pub key: String,
    /// Value.
    pub value: String,
}

/// A setting to override on every host (`value`), or the override to
/// remove so the hosts inherit again (`value` null).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SettingChange {
    /// Setting key, such as `check.interval_seconds`.
    pub key: String,
    /// The value; null removes the override.
    #[schema(value_type = Object)]
    pub value: Option<Value>,
}

/// What to change on which hosts. Only what is given changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct BulkEdit {
    /// The hosts (1 to 1,000).
    pub host_ids: Vec<i64>,
    /// Move them to this folder.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// Tags to set or clear.
    #[serde(default)]
    pub tags: Vec<TagChange>,
    /// Labels to set (a host's own label with the same key is replaced).
    #[serde(default)]
    pub set_labels: Vec<LabelChange>,
    /// Label keys to remove (the hosts' own labels only).
    #[serde(default)]
    pub remove_labels: Vec<String>,
    /// Settings to override or inherit again.
    #[serde(default)]
    pub settings: Vec<SettingChange>,
}

/// One thing that changes on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldChange {
    /// What: `Folder`, `Tag: Role`, `Label: rack`,
    /// `Setting: check.interval_seconds`.
    pub field: String,
    /// Before, with where it came from; none when there was nothing.
    pub before: Option<String>,
    /// After; none when it goes away.
    pub after: Option<String>,
}

/// A host the edit changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostChanges {
    /// Host id.
    pub host_id: i64,
    /// Host name.
    pub name: String,
    /// What changes, by field.
    pub changes: Vec<FieldChange>,
}

/// A preview, or what was applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct BulkResult {
    /// Identifies this preview; send it back to apply exactly this.
    pub preview_id: String,
    /// True once applied.
    pub applied: bool,
    /// Hosts that change, by name.
    pub hosts: Vec<HostChanges>,
    /// How many hosts change.
    pub changed: usize,
    /// How many hosts are already as asked.
    pub unchanged: usize,
}

/// Why a bulk edit was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum BulkError {
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// A host is missing or out of scope.
    #[error("A host was not found.")]
    NotFound,
    /// Afterwards these hosts would be outside every host group the
    /// caller may edit.
    #[error("Your roles would no longer let you edit {}: they would leave your host groups.", .0.join(", "))]
    NotYours(Vec<String>),
    /// Something changed since the preview.
    #[error("The hosts changed since the preview. Look at the new preview before applying.")]
    Stale,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for BulkError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl From<TagError> for BulkError {
    fn from(e: TagError) -> Self {
        match e {
            TagError::Store(e) => Self::Store(e),
            TagError::Invalid(_, m) => Self::Invalid("tags", m),
            other => Self::Invalid("tags", other.to_string()),
        }
    }
}

impl From<HostGroupError> for BulkError {
    fn from(e: HostGroupError) -> Self {
        match e {
            HostGroupError::Store(e) => Self::Store(e),
            other => Self::Invalid("host_ids", other.to_string()),
        }
    }
}

fn invalid(field: &'static str, msg: &str) -> BulkError {
    BulkError::Invalid(field, msg.to_owned())
}

/// The edit with its input checked and put in a fixed order.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Checked {
    host_ids: Vec<i64>,
    folder_id: Option<i64>,
    tags: Vec<TagChange>,
    set_labels: Vec<(String, String)>,
    remove_labels: Vec<String>,
    settings: Vec<SettingChange>,
}

fn check(edit: &BulkEdit) -> Result<Checked, BulkError> {
    let host_ids: Vec<i64> = edit
        .host_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if host_ids.is_empty() {
        return Err(invalid("host_ids", "Pick at least one host."));
    }
    if host_ids.len() > MAX_HOSTS {
        return Err(invalid("host_ids", "Edit at most 1,000 hosts at once."));
    }
    if edit.folder_id.is_none()
        && edit.tags.is_empty()
        && edit.set_labels.is_empty()
        && edit.remove_labels.is_empty()
        && edit.settings.is_empty()
    {
        return Err(invalid("changes", "Pick at least one thing to change."));
    }
    let mut tags = edit.tags.clone();
    tags.sort_by_key(|t| t.group_id);
    if tags.windows(2).any(|w| w[0].group_id == w[1].group_id) {
        return Err(invalid("tags", "Each tag group can be changed once."));
    }
    let mut set_labels = Vec::with_capacity(edit.set_labels.len());
    for l in &edit.set_labels {
        let (k, v) =
            check_label(&l.key, &l.value).map_err(|e| BulkError::Invalid("set_labels", e.to_string()))?;
        if set_labels.iter().any(|(w, _): &(String, String)| *w == k) {
            return Err(invalid("set_labels", &format!("The key \"{k}\" is used twice.")));
        }
        set_labels.push((k, v));
    }
    set_labels.sort();
    let remove_labels: Vec<String> = edit
        .remove_labels
        .iter()
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if let Some(k) = remove_labels
        .iter()
        .find(|k| set_labels.iter().any(|(s, _)| s == *k))
    {
        return Err(invalid(
            "remove_labels",
            &format!("The key \"{k}\" is both set and removed."),
        ));
    }
    let mut settings = edit.settings.clone();
    settings.sort_by(|a, b| a.key.cmp(&b.key));
    if settings.windows(2).any(|w| w[0].key == w[1].key) {
        return Err(invalid("settings", "Each setting can be changed once."));
    }
    Ok(Checked {
        host_ids,
        folder_id: edit.folder_id,
        tags,
        set_labels,
        remove_labels,
        settings,
    })
}

fn tag_source(s: &TagSource) -> String {
    match s {
        TagSource::Host => "set on the host".to_owned(),
        TagSource::Folder { folder_name, .. } => format!("from folder {folder_name}"),
        TagSource::Automatic => "automatic".to_owned(),
        TagSource::Default => "default".to_owned(),
        TagSource::Site => "from the folder".to_owned(),
    }
}

fn setting_source(s: &Source) -> String {
    match s {
        Source::Check => "set on the check".to_owned(),
        Source::Host => "set on the host".to_owned(),
        Source::Rule { rule_id } => format!("from rule {rule_id}"),
        Source::Folder { folder_name, .. } => format!("from folder {folder_name}"),
        Source::Profile { profile } => format!("from profile {profile}"),
        Source::Global => "default".to_owned(),
    }
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) if s.is_empty() => "(none)".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What a person sees of each host, by field.
type Snapshot = BTreeMap<i64, BTreeMap<String, String>>;

async fn snapshot(conn: &mut PgConnection, ids: &[i64]) -> Result<Snapshot, BulkError> {
    let folder_views: HashMap<i64, Vec<String>> = crate::folders::views(&folders::list(conn).await?)
        .into_iter()
        .map(|f| (f.id, f.path))
        .collect();
    let mut placed = Vec::with_capacity(ids.len());
    let mut out = Snapshot::new();
    for &id in ids {
        let host = hosts::get(conn, id, false).await?.ok_or(BulkError::NotFound)?;
        let path = folder_views.get(&host.folder_id).cloned().unwrap_or_default();
        let folder = if path.is_empty() {
            "All hosts".to_owned()
        } else {
            path.join(" / ")
        };
        out.insert(id, BTreeMap::from([("Folder".to_owned(), folder)]));
        placed.push((id, host.folder_id));
    }
    let wanted: BTreeSet<i64> = ids.iter().copied().collect();
    for (host, views) in crate::tags::resolved_views(conn, &placed).await? {
        let fields = out.entry(host).or_default();
        for t in views {
            if let (Some(choice), Some(source)) = (t.choice, t.source) {
                fields.insert(
                    format!("Tag: {}", t.group),
                    format!("{choice} ({})", tag_source(&source)),
                );
            }
        }
    }
    for l in labels::list(conn, None).await? {
        if wanted.contains(&l.host_id) {
            let value = if l.automatic {
                format!("{} (automatic)", l.value)
            } else {
                l.value
            };
            out.entry(l.host_id)
                .or_default()
                .insert(format!("Label: {}", l.key), value);
        }
    }
    let eval = crate::rules::Evaluator::load(conn).await?;
    let credentials = crate::credentials::names(conn).await?;
    for &id in ids {
        let fields = out.entry(id).or_default();
        for s in eval.settings(id).unwrap_or_default() {
            let value = if crate::credentials::is_setting(&s.key) {
                crate::credentials::in_words(&s.value, &credentials)
            } else {
                show(&s.value)
            };
            fields.insert(
                format!("Setting: {}", s.key),
                format!("{value} ({})", setting_source(&s.source)),
            );
        }
    }
    Ok(out)
}

/// These hosts as they are, for a fingerprint.
pub(crate) async fn as_they_are(conn: &mut PgConnection, ids: &[i64]) -> Result<String, StoreError> {
    match snapshot(conn, ids).await {
        Ok(s) => Ok(json!(s).to_string()),
        Err(BulkError::Store(e)) => Err(e),
        // One is gone, which is an answer too.
        Err(e) => Ok(e.to_string()),
    }
}

fn diff(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<FieldChange> {
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter(|k| before.get(*k) != after.get(*k))
        .map(|k| FieldChange {
            field: k.clone(),
            before: before.get(k).cloned(),
            after: after.get(k).cloned(),
        })
        .collect()
}

/// Whether to keep what was done.
#[derive(Debug, Clone, Copy)]
enum Mode<'a> {
    /// No: the caller undoes it.
    Look,
    /// If it is still what this preview showed.
    Shown(&'a str),
    /// Yes.
    Any,
}

/// The bulk edit service.
#[derive(Debug, Clone)]
pub struct BulkEdits {
    store: Store,
}

impl BulkEdits {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Shows what the edit would change, changing nothing.
    pub async fn preview(&self, access: &Access, edit: &BulkEdit) -> Result<BulkResult, BulkError> {
        let mut tx = self.store.pool().begin().await?;
        let shown = Self::run(
            &mut tx,
            access,
            edit,
            Mode::Look,
            &Actor::system("preview"),
            &Origin::default(),
        )
        .await?;
        tx.rollback().await?;
        Ok(shown)
    }

    /// Applies the edit, if it still does what preview `preview_id`
    /// showed; otherwise [`BulkError::Stale`] and nothing changes.
    pub async fn apply(
        &self,
        access: &Access,
        edit: &BulkEdit,
        preview_id: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<BulkResult, BulkError> {
        let mut tx = self.store.pool().begin().await?;
        let done = Self::run(&mut tx, access, edit, Mode::Shown(preview_id), actor, origin).await?;
        tx.commit().await?;
        Ok(done)
    }

    /// Applies the edit as it comes, in this transaction (pending changes
    /// have a preview of their own).
    pub(crate) async fn apply_in(
        conn: &mut PgConnection,
        access: &Access,
        edit: &BulkEdit,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<BulkResult, BulkError> {
        Self::run(conn, access, edit, Mode::Any, actor, origin).await
    }

    async fn run(
        tx: &mut PgConnection,
        access: &Access,
        edit: &BulkEdit,
        mode: Mode<'_>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<BulkResult, BulkError> {
        let edit = check(edit)?;
        folders::lock_tree(&mut *tx).await?;
        tags::lock(&mut *tx).await?;
        let mut names = HashMap::with_capacity(edit.host_ids.len());
        for &id in &edit.host_ids {
            let host = hosts::get(&mut *tx, id, true)
                .await?
                .filter(|h| access.scope.sees_folder(h.folder_id))
                .ok_or(BulkError::NotFound)?;
            names.insert(id, host.name);
        }
        if let Some(folder) = edit.folder_id
            && (folders::get(&mut *tx, folder).await?.is_none() || !access.scope.sees_folder(folder))
        {
            return Err(invalid("folder_id", "The folder to move into was not found."));
        }
        for t in &edit.tags {
            match t.choice_id {
                Some(choice) => {
                    Tags::checked(&mut *tx, t.group_id, choice).await?;
                }
                None => {
                    let group = tags::groups(&mut *tx)
                        .await?
                        .into_iter()
                        .find(|g| g.id == t.group_id)
                        .ok_or_else(|| invalid("tags", "The tag group was not found."))?;
                    if group.built_in.as_deref() == Some("site") {
                        return Err(invalid(
                            "tags",
                            "Site comes from the folder; move the hosts to change it.",
                        ));
                    }
                }
            }
        }
        let mut settings = Vec::with_capacity(edit.settings.len());
        for s in &edit.settings {
            let value = match &s.value {
                Some(v) => Some(
                    crate::folders::check_setting(&mut *tx, &s.key, v)
                        .await
                        .map_err(|e| setting_error(&s.key, e))?,
                ),
                None if crate::folders::resolve::InheritedDef::find(&s.key).is_none() => {
                    return Err(BulkError::Invalid(
                        "settings",
                        format!("There is no setting named {}.", s.key),
                    ));
                }
                None => None,
            };
            settings.push((s.key.clone(), value));
        }

        let before = snapshot(&mut *tx, &edit.host_ids).await?;
        for &id in &edit.host_ids {
            if let Some(folder) = edit.folder_id {
                hosts::set_folder(&mut *tx, id, folder).await?;
            }
            for t in &edit.tags {
                match t.choice_id {
                    Some(choice) => {
                        tags::set_host_tag(&mut *tx, id, t.group_id, choice, true).await?;
                        tags::drop_suggestion(&mut *tx, id, t.group_id).await?;
                    }
                    None => {
                        tags::unset_host_tag(&mut *tx, id, t.group_id, false).await?;
                    }
                }
            }
            if !edit.set_labels.is_empty() || !edit.remove_labels.is_empty() {
                set_labels(&mut *tx, id, &names[&id], &edit).await?;
            }
            for (key, value) in &settings {
                match value {
                    Some(v) => hosts::set_setting(&mut *tx, id, key, v).await?,
                    None => {
                        hosts::unset_setting(&mut *tx, id, key).await?;
                    }
                }
            }
            crate::tags::autofill(&mut *tx, id).await?;
        }
        // Where the hosts are now, since the edit can move them.
        for (_, value) in settings.iter().filter(|(k, _)| crate::credentials::is_setting(k)) {
            if let Some(v) = value
                && let Some(why) = crate::credentials::refused_on_hosts(&mut *tx, &edit.host_ids, v).await?
            {
                return Err(BulkError::Invalid("settings", why));
            }
        }
        let after = snapshot(&mut *tx, &edit.host_ids).await?;

        if !access.can_everywhere(Permission::InventoryEdit) {
            let members = HostGroups::membership(&mut *tx).await?;
            let lost: Vec<String> = edit
                .host_ids
                .iter()
                .filter(|id| !access.allows_host(Permission::InventoryEdit, **id, &members))
                .map(|id| names[id].clone())
                .collect();
            if !lost.is_empty() {
                return Err(BulkError::NotYours(lost));
            }
        }

        let mut changed = Vec::new();
        for &id in &edit.host_ids {
            let empty = BTreeMap::new();
            let changes = diff(
                before.get(&id).unwrap_or(&empty),
                after.get(&id).unwrap_or(&empty),
            );
            if !changes.is_empty() {
                changed.push(HostChanges {
                    host_id: id,
                    name: names[&id].clone(),
                    changes,
                });
            }
        }
        changed.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.host_id.cmp(&b.host_id))
        });
        let preview_id = {
            let canonical = json!({ "edit": edit, "hosts": changed });
            let digest = Sha256::digest(canonical.to_string().as_bytes());
            digest
                .iter()
                .take(16)
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let mut result = BulkResult {
            preview_id,
            applied: false,
            changed: changed.len(),
            unchanged: edit.host_ids.len() - changed.len(),
            hosts: changed,
        };
        match mode {
            Mode::Look => return Ok(result),
            Mode::Shown(id) if id != result.preview_id => return Err(BulkError::Stale),
            Mode::Shown(_) | Mode::Any => {}
        }
        for h in &result.hosts {
            audit::record_change(
                &mut *tx,
                actor,
                origin,
                &Change {
                    object_type: "host_bulk_edit",
                    object_id: &h.host_id.to_string(),
                    action: ChangeAction::Update,
                    before: Some(
                        json!({ "host_id": h.host_id, "name": h.name, "fields": before.get(&h.host_id) }),
                    ),
                    after: Some(
                        json!({ "host_id": h.host_id, "name": h.name, "fields": after.get(&h.host_id) }),
                    ),
                },
            )
            .await?;
        }
        audit::audit(
            &mut *tx,
            actor,
            origin,
            &AuditEvent {
                action: "hosts.bulk_edit",
                outcome: Outcome::Success,
                target: None,
                detail: json!({
                    "preview_id": result.preview_id,
                    "hosts": edit.host_ids.len(),
                    "changed": result.changed,
                    "folder_id": edit.folder_id,
                    "tags": edit.tags,
                    "set_labels": edit.set_labels,
                    "remove_labels": edit.remove_labels,
                    "settings": edit.settings,
                }),
            },
        )
        .await?;
        result.applied = true;
        Ok(result)
    }
}

fn setting_error(key: &str, e: FolderError) -> BulkError {
    match e {
        FolderError::Store(e) => BulkError::Store(e),
        FolderError::UnknownSetting(k) => {
            BulkError::Invalid("settings", format!("There is no setting named {k}."))
        }
        other => BulkError::Invalid("settings", format!("{key}: {other}")),
    }
}

/// Sets and removes a host's own labels; Sentinel's automatic labels stay
/// and cannot be replaced.
async fn set_labels(conn: &mut PgConnection, host: i64, name: &str, edit: &Checked) -> Result<(), BulkError> {
    let current = labels::list(conn, Some(host)).await?;
    if let Some(a) = current
        .iter()
        .find(|c| c.automatic && edit.set_labels.iter().any(|(k, _)| *k == c.key))
    {
        return Err(BulkError::Invalid(
            "set_labels",
            format!(
                "Sentinel sets \"{}\" on {name}; it cannot be changed by hand.",
                a.key
            ),
        ));
    }
    let mut own: BTreeMap<String, String> = current
        .into_iter()
        .filter(|c| !c.automatic)
        .map(|c| (c.key, c.value))
        .collect();
    for k in &edit.remove_labels {
        own.remove(k);
    }
    for (k, v) in &edit.set_labels {
        own.insert(k.clone(), v.clone());
    }
    if own.len() > MAX_LABELS {
        return Err(BulkError::Invalid(
            "set_labels",
            format!("{name} would have more than 50 labels of its own."),
        ));
    }
    let own: Vec<(String, String)> = own.into_iter().collect();
    labels::replace_manual(conn, host, &own).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit() -> BulkEdit {
        BulkEdit {
            host_ids: vec![3, 1, 3],
            folder_id: Some(2),
            ..BulkEdit::default()
        }
    }

    #[test]
    fn input_is_checked_and_ordered() {
        let c = check(&edit()).ok();
        assert_eq!(c.map(|c| c.host_ids), Some(vec![1, 3]));
        assert!(matches!(
            check(&BulkEdit {
                folder_id: None,
                ..edit()
            }),
            Err(BulkError::Invalid("changes", _))
        ));
        assert!(matches!(
            check(&BulkEdit {
                host_ids: vec![],
                ..edit()
            }),
            Err(BulkError::Invalid("host_ids", _))
        ));
        assert!(matches!(
            check(&BulkEdit {
                host_ids: (1..=1001).collect(),
                ..edit()
            }),
            Err(BulkError::Invalid("host_ids", _))
        ));
        let tag = |g, c| TagChange {
            group_id: g,
            choice_id: c,
        };
        assert!(matches!(
            check(&BulkEdit {
                tags: vec![tag(1, Some(2)), tag(1, None)],
                ..edit()
            }),
            Err(BulkError::Invalid("tags", _))
        ));
        let label = |k: &str, v: &str| LabelChange {
            key: k.to_owned(),
            value: v.to_owned(),
        };
        let c = check(&BulkEdit {
            set_labels: vec![label(" Rack ", " A1 "), label("app", "erp")],
            remove_labels: vec!["Old".to_owned(), "old".to_owned(), " ".to_owned()],
            ..edit()
        })
        .ok();
        assert_eq!(
            c.map(|c| (c.set_labels, c.remove_labels)),
            Some((
                vec![
                    ("app".to_owned(), "erp".to_owned()),
                    ("rack".to_owned(), "A1".to_owned())
                ],
                vec!["old".to_owned()]
            ))
        );
        assert!(matches!(
            check(&BulkEdit {
                set_labels: vec![label("rack", "A1")],
                remove_labels: vec!["RACK".to_owned()],
                ..edit()
            }),
            Err(BulkError::Invalid("remove_labels", _))
        ));
        assert!(matches!(
            check(&BulkEdit {
                set_labels: vec![label("bad key", "x")],
                ..edit()
            }),
            Err(BulkError::Invalid("set_labels", _))
        ));
    }

    #[test]
    fn diff_lists_only_what_changes() {
        let a = BTreeMap::from([
            ("Folder".to_owned(), "HQ".to_owned()),
            ("Label: rack".to_owned(), "A1".to_owned()),
        ]);
        let b = BTreeMap::from([
            ("Folder".to_owned(), "Annex".to_owned()),
            ("Label: app".to_owned(), "erp".to_owned()),
            ("Label: rack".to_owned(), "A1".to_owned()),
        ]);
        let d = diff(&a, &b);
        assert_eq!(
            d.iter().map(|c| c.field.as_str()).collect::<Vec<_>>(),
            vec!["Folder", "Label: app"]
        );
        assert_eq!(d[1].before, None);
        assert!(diff(&a, &a).is_empty());
    }

    #[test]
    fn values_read_plainly() {
        assert_eq!(show(&json!("")), "(none)");
        assert_eq!(show(&json!("UTC")), "UTC");
        assert_eq!(show(&json!(60)), "60");
        assert_eq!(setting_source(&Source::Global), "default");
        assert_eq!(tag_source(&TagSource::Host), "set on the host");
    }
}
