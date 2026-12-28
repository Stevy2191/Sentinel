//! Which devices are copied, and how.

use std::collections::HashMap;

use sentinel_configs::Dialect;
use sentinel_ssh::System;
use sentinel_store::device_configs::{self as store, CopyRow};
use sentinel_store::{StoreError, credentials as saved};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::credentials::{Places, SSH_SETTING};
use crate::devices::profiles;
use crate::rules::Evaluator;

/// Whether a device is copied.
pub const BACKUP: &str = "config.backup";
/// What a device runs, when a person says so.
pub const SYSTEM: &str = "config.system";
/// ... and when Sentinel finds out by itself.
pub const AUTO: &str = "auto";
/// The choices of [`SYSTEM`].
pub const SYSTEMS: &[&str] = &[AUTO, "cisco_ios", "fortigate", "edgeswitch", "fortiswitch"];

/// How the configuration of a system is written.
pub fn dialect(system: System) -> Dialect {
    match system {
        System::CiscoIos => Dialect::Cisco,
        System::FortiGate | System::FortiSwitch => Dialect::Fortinet,
        System::EdgeSwitch => Dialect::EdgeSwitch,
    }
}

/// What a device with this profile runs.
fn system_of(profile: &str) -> Option<System> {
    let all = profiles::current();
    std::iter::once(profile)
        .chain(all.ancestors(profile))
        .find_map(|p| match p {
            "cisco-ios" => Some(System::CiscoIos),
            "fortigate" => Some(System::FortiGate),
            "fortiswitch" => Some(System::FortiSwitch),
            "edgeswitch" => Some(System::EdgeSwitch),
            _ => None,
        })
}

/// How a device is copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// What it runs; none when Sentinel cannot copy it.
    pub system: Option<System>,
    /// It is to be copied.
    pub on: bool,
    /// The sign-ins to try, in order.
    pub credentials: Vec<i64>,
}

/// How the copies of a device are doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CopyState {
    /// The last one worked.
    Ok,
    /// It is being copied.
    Running,
    /// It will be copied in a moment.
    Waiting,
    /// A rule added the host, and it gets no password until a person asks for
    /// the first copy.
    FirstByHand,
    /// The last one failed.
    Failing,
    /// The device has another SSH key than before.
    KeyChanged,
    /// No SSH credential is meant for it.
    NoSignIn,
    /// Somebody turned it off, or Sentinel does not know what it runs.
    Off,
}

impl Plan {
    /// How it is doing. `unmet`: see [`store::CopyHost`].
    pub fn state(&self, row: Option<&CopyRow>, unmet: bool) -> CopyState {
        if !self.on || self.system.is_none() {
            return CopyState::Off;
        }
        match row {
            Some(r) if r.running => CopyState::Running,
            Some(r) if r.asked_at.is_some() && r.own_credential_id.is_some() => CopyState::Waiting,
            _ if self.credentials.is_empty() => CopyState::NoSignIn,
            Some(r) if r.asked_at.is_some() => CopyState::Waiting,
            Some(r) if r.new_key => CopyState::KeyChanged,
            Some(r) if !r.error.is_empty() => CopyState::Failing,
            Some(r) if r.tried_at.is_some() => CopyState::Ok,
            _ if unmet => CopyState::FirstByHand,
            _ => CopyState::Waiting,
        }
    }
}

/// The plan of every device.
pub struct Plans {
    /// Settings, folders and host groups of every host.
    pub eval: Evaluator,
    places: Places,
    profiles: HashMap<i64, String>,
}

impl Plans {
    /// Reads them.
    pub async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        Ok(Self {
            eval: Evaluator::load(&mut *conn).await?,
            places: Places::load(&mut *conn).await?,
            profiles: store::profiles(conn).await?.into_iter().collect(),
        })
    }

    /// That of a host.
    pub fn of(&self, host: i64) -> Plan {
        let said = self.eval.value(host, SYSTEM);
        let system = match said.as_ref().and_then(|v| v.as_str()) {
            Some(s) if s != AUTO => System::from_key(s),
            _ => self.profiles.get(&host).and_then(|p| system_of(p)),
        };
        Plan {
            system,
            on: self.eval.value(host, BACKUP).and_then(|v| v.as_bool()) == Some(true),
            credentials: self.places.usable_of(&self.eval, host, SSH_SETTING),
        }
    }
}

/// The sign-ins of a plan, ready to open. The one that worked last comes
/// first.
pub async fn sealed(
    conn: &mut PgConnection,
    plan: &Plan,
    last: Option<i64>,
) -> Result<Vec<saved::Sealed>, StoreError> {
    let mut all = saved::sealed(conn, &plan.credentials).await?;
    all.sort_by_key(|c| {
        let place = plan.credentials.iter().position(|id| *id == c.id);
        (Some(c.id) != last, place)
    });
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_profile_runs() {
        for (profile, want) in [
            ("cisco-ios", Some(System::CiscoIos)),
            ("cisco-ios-xe", Some(System::CiscoIos)),
            ("cisco-nx-os", None),
            ("fortigate", Some(System::FortiGate)),
            ("fortiswitch", Some(System::FortiSwitch)),
            ("edgeswitch", Some(System::EdgeSwitch)),
            ("unifi-switch", None),
            ("our-gone", None),
        ] {
            assert_eq!(system_of(profile), want, "{profile}");
        }
        // The choices are those that Sentinel can read.
        let known: Vec<&str> = System::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(SYSTEMS[1..], known);
    }

    #[test]
    fn states() {
        let plan = Plan {
            system: Some(System::CiscoIos),
            on: true,
            credentials: vec![1],
        };
        assert_eq!(plan.state(None, false), CopyState::Waiting);
        assert_eq!(plan.state(None, true), CopyState::FirstByHand);
        let ok = CopyRow {
            tried_at: Some(1),
            ..CopyRow::default()
        };
        assert_eq!(plan.state(Some(&ok), false), CopyState::Ok);
        let failing = CopyRow {
            error: "No SSH answer.".to_owned(),
            ..ok.clone()
        };
        assert_eq!(plan.state(Some(&failing), false), CopyState::Failing);
        let key = CopyRow {
            new_key: true,
            ..failing
        };
        assert_eq!(plan.state(Some(&key), false), CopyState::KeyChanged);
        let nobody = Plan {
            credentials: Vec::new(),
            ..plan.clone()
        };
        assert_eq!(nobody.state(Some(&ok), false), CopyState::NoSignIn);
        assert_eq!(Plan { on: false, ..plan }.state(Some(&ok), false), CopyState::Off);
    }
}
