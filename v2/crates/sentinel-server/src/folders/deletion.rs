//! Deleting a folder or site with the folders inside it. What would go along
//! is said first, and the caller names the folders it confirmed: a folder
//! that came later is never deleted unseen. A host is never deleted with its
//! folder, and nothing that uses a folder changes by itself: access limited
//! to it would become wider, a rule or credential would mean something else.

use std::collections::HashSet;

use sentinel_store::audit::{Actor, ChangeAction, Origin};
use sentinel_store::folders::{self, ROOT};
use serde::Serialize;
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use super::{FolderError, FolderView, Folders, record, see, views};
use crate::access::Scope;
use crate::alerts::actions::{self, Uses};

/// What keeps a folder from being deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Blocker {
    /// Hosts are inside.
    Hosts,
    /// Someone's access is limited to it.
    Access,
    /// A host group matches on it.
    HostGroup,
    /// A rule matches on it.
    Rule,
    /// An alert action matches on it.
    Action,
    /// A credential is meant for it.
    Credential,
    /// A redundancy group belongs to it, which has a check of its own.
    Redundancy,
}

/// One thing that has to change first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InTheWay {
    /// What it is.
    pub what: Blocker,
    /// The folder it is about: the one to delete, or one inside it.
    pub folder_id: i64,
    /// The same in a sentence.
    pub text: String,
}

/// A folder inside the one to delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FolderInside {
    /// Id.
    pub id: i64,
    /// Names, starting below the folder to delete.
    pub path: Vec<String>,
}

/// What deleting a folder does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Deletion {
    /// Every folder inside it, by path. They are deleted too.
    pub folders: Vec<FolderInside>,
    /// Circuits that are deleted too.
    pub circuits: Vec<String>,
    /// Install tokens of the agent that stop working.
    pub install_tokens: Vec<String>,
    /// Scans and rules of Discovery that no longer put devices there.
    pub discovery: Vec<String>,
    /// What has to change first; empty when it can be deleted.
    pub in_the_way: Vec<InTheWay>,
}

impl Folders {
    /// What deleting this folder takes along, and what is in the way.
    pub async fn deletion(&self, scope: &Scope, id: i64) -> Result<Deletion, FolderError> {
        may_go(scope, id)?;
        let mut conn = self.store.pool().acquire().await?;
        let tree = subtree(&mut conn, id).await?;
        let ids: Vec<i64> = tree.iter().map(|f| f.id).collect();
        let along = folders::along(&mut conn, &ids).await?;
        let skip = tree[0].path.len();
        Ok(Deletion {
            folders: tree[1..]
                .iter()
                .map(|f| FolderInside {
                    id: f.id,
                    path: f.path[skip..].to_vec(),
                })
                .collect(),
            circuits: along.circuits,
            install_tokens: along.install_tokens,
            discovery: along.discovery,
            in_the_way: in_the_way(&mut conn, &tree).await?,
        })
    }

    /// Deletes a folder with the folders inside it, which are `with`.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        with: &[i64],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.delete_in(&mut conn, scope, id, with, actor, origin).await
    }

    /// [`Self::delete`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn delete_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        with: &[i64],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), FolderError> {
        may_go(scope, id)?;
        let mut tx = conn.begin().await?;
        folders::lock_tree(&mut tx).await?;
        let tree = subtree(&mut tx, id).await?;
        let confirmed: HashSet<i64> = with.iter().copied().collect();
        if tree[1..].iter().any(|f| !confirmed.contains(&f.id)) {
            return Err(if with.is_empty() {
                FolderError::NotEmpty
            } else {
                FolderError::OthersInside
            });
        }
        if let Some(first) = in_the_way(&mut tx, &tree).await?.into_iter().next() {
            return Err(FolderError::InUse(first.text));
        }
        // From the bottom up: a parent comes before what is inside it.
        for f in tree.iter().rev() {
            folders::delete(&mut tx, f.id).await?;
            record(&mut tx, actor, origin, f.id, ChangeAction::Delete, Some(f), None).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

fn may_go(scope: &Scope, id: i64) -> Result<(), FolderError> {
    see(scope, id)?;
    if id == ROOT {
        return Err(FolderError::Root);
    }
    if scope.is_root(id) {
        return Err(FolderError::ScopeRoot);
    }
    Ok(())
}

/// The folder, then every folder inside it by path. Never empty.
async fn subtree(conn: &mut PgConnection, id: i64) -> Result<Vec<FolderView>, FolderError> {
    let all = views(&folders::list(conn).await?);
    let top = all.iter().find(|f| f.id == id).ok_or(FolderError::NotFound)?;
    // Paths are unique, except in upper and lower case, and names hold no slash.
    let mut tree: Vec<FolderView> = all
        .iter()
        .filter(|f| f.path.starts_with(&top.path))
        .cloned()
        .collect();
    tree.sort_by_cached_key(|f| f.path.iter().map(|n| n.to_lowercase()).collect::<Vec<_>>());
    Ok(tree)
}

async fn in_the_way(conn: &mut PgConnection, tree: &[FolderView]) -> Result<Vec<InTheWay>, FolderError> {
    let mut out = Vec::new();
    let ids: HashSet<i64> = tree.iter().map(|f| f.id).collect();
    let hosts: i64 = sentinel_store::hosts::count_by_folder(conn)
        .await?
        .iter()
        .filter(|(folder, _)| ids.contains(folder))
        .map(|(_, n)| n)
        .sum();
    if hosts > 0 {
        out.push(InTheWay {
            what: Blocker::Hosts,
            folder_id: tree[0].id,
            text: if hosts == 1 {
                "1 host is inside. Move or delete it first.".to_owned()
            } else {
                format!("{hosts} hosts are inside. Move or delete them first.")
            },
        });
    }
    for f in tree {
        let at = f.path.join(" / ");
        let mut add = |what, text| {
            out.push(InTheWay {
                what,
                folder_id: f.id,
                text,
            });
        };
        if sentinel_store::roles::folder_scoped(conn, f.id).await? {
            add(Blocker::Access, format!("Someone's access is limited to {at}."));
        }
        for g in sentinel_store::host_groups::using_folder(conn, f.id).await? {
            add(Blocker::HostGroup, format!("The host group \"{g}\" uses {at}."));
        }
        for rule in sentinel_store::rules::using_folder(conn, f.id).await? {
            if let Some(r) = crate::rules::describe(&[rule]) {
                add(Blocker::Rule, format!("{at} is used by {r}."));
            }
        }
        if let Some(a) = actions::using(conn, &Uses::Folder(f.id)).await? {
            add(Blocker::Action, format!("{at} is used by {a}."));
        }
        for c in sentinel_store::credentials::using_folder(conn, f.id).await? {
            add(
                Blocker::Credential,
                format!("The credential \"{c}\" is meant for {at}."),
            );
        }
        for g in sentinel_store::redundancy::at_folder(conn, f.id).await? {
            add(
                Blocker::Redundancy,
                format!("The redundancy group \"{g}\" belongs to {at}."),
            );
        }
    }
    Ok(out)
}
