//! The locks of everything that can be configured, taken together.
//!
//! Each audit entry takes the audit log's own lock until the end of the
//! transaction (migration 0002), so the last lock anyone takes must be that
//! one. A change of one kind takes its lock first and is recorded at the
//! end. Work that changes several kinds, and so records in between, takes
//! all of them here first; otherwise it holds the audit log while it waits
//! for someone who waits for the audit log.

use sqlx::PgConnection;

use crate::{StoreError, alerts, folders, host_groups, host_parents, rules, service_dependencies, tags};

/// Takes them all, always in the same order, until the transaction ends.
/// Call it before the first audit entry. The transaction may hold the folder
/// tree already, but none of the others.
pub async fn configuration(conn: &mut PgConnection) -> Result<(), StoreError> {
    folders::lock_tree(conn).await?;
    tags::lock(conn).await?;
    rules::lock(conn).await?;
    host_parents::lock(conn).await?;
    service_dependencies::lock(conn).await?;
    host_groups::lock(conn).await?;
    alerts::lock_actions(conn).await
}
