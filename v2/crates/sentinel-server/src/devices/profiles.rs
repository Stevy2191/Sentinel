//! The device profiles as they are now: those that ship and people's own
//! (phase 3, C6). There is one library for the whole program; saving a
//! profile puts a new one in its place. Developer notes:
//! `v2/docs/dev/device-profiles.md`.

use std::sync::{Arc, LazyLock, RwLock};

use sentinel_profiles::library::{Broken, Library, Own};
use sentinel_store::{Store, StoreError, device_profiles};

/// The library, and how often it was replaced.
static NOW: LazyLock<RwLock<(Arc<Library>, u64)>> = LazyLock::new(|| {
    // A test makes sure that those that ship can be read.
    let shipped = Library::new([]).unwrap_or_else(|e| {
        tracing::error!(error = %e, "the device profiles cannot be read");
        Library::default()
    });
    RwLock::new((Arc::new(shipped), 0))
});

/// All profiles as they are now.
pub fn current() -> Arc<Library> {
    Arc::clone(&NOW.read().unwrap_or_else(std::sync::PoisonError::into_inner).0)
}

/// Changes when the profiles do: what was worked out from them is old then.
pub fn generation() -> u64 {
    NOW.read().unwrap_or_else(std::sync::PoisonError::into_inner).1
}

/// The library with these of people's own, and those of them that do not
/// work.
pub fn with(own: &[device_profiles::OwnProfile]) -> (Library, Vec<Broken>) {
    Library::with_own(own.iter().map(|p| Own {
        source: &p.source,
        hidden: p.hidden,
    }))
}

/// Reads people's own from the database, at the start and after a change.
pub async fn reload(store: &Store) -> Result<(), StoreError> {
    let mut conn = store.pool().acquire().await?;
    let own = device_profiles::list(&mut conn).await?;
    drop(conn);
    let (library, broken) = with(&own);
    for b in &broken {
        tracing::warn!(profile = %b.id, error = %b.error, "a device profile does not work and is not used");
    }
    let mut now = NOW.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    *now = (Arc::new(library), now.1 + 1);
    Ok(())
}
