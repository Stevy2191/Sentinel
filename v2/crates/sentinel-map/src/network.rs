//! What is drawn: devices, the sites they are in and the cables between
//! them. The caller has already left out what does not belong on a map.

use serde::{Deserialize, Serialize};

/// A row of the map, from the top down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// The outside world.
    Internet,
    /// Firewalls and routers.
    Edge,
    /// The switches everything meets at.
    Core,
    /// Switches with other switches below them.
    Distribution,
    /// Switches with only end devices below them.
    Access,
}

/// What a box stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The internet: no device of ours.
    Internet,
    /// A router.
    Router,
    /// A firewall.
    Firewall,
    /// A switch.
    Switch,
    /// Anything else that someone wants on the map.
    Other,
}

/// A site: devices of one site stand together in a frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// Its id.
    pub id: i64,
    /// The one the others hang from.
    pub main: bool,
}

/// A device. Its name is not here on purpose: a name never decides where
/// something goes, so renaming a device moves nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Its id. The internet can have any that no device has.
    pub id: i64,
    /// Its site. The internet can be in none, and is then shared by all.
    pub site: Option<i64>,
    /// What it is.
    pub kind: Kind,
    /// Its row, when somebody said so (the Role tag). Else it is found from
    /// how far the device is from the edge.
    pub tier: Option<Tier>,
}

/// A cable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// Its id.
    pub id: i64,
    /// The device on one end.
    pub a: i64,
    /// And on the other.
    pub b: i64,
    /// It only carries traffic when another one fails.
    pub standby: bool,
    /// It only keeps two devices of a pair in step.
    pub pair: bool,
    /// It has a name of its own, and needs room for it.
    #[serde(default)]
    pub named: bool,
}

/// A network to draw.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    /// Its sites.
    pub sites: Vec<Site>,
    /// Its devices.
    pub devices: Vec<Device>,
    /// The cables between them.
    pub links: Vec<Link>,
    /// The site that somebody put in the middle, with the others around it.
    /// Without one, a new layout finds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<i64>,
    /// Without frames: only the rows, with their names on the left. Which
    /// site a device is in says nothing then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}
