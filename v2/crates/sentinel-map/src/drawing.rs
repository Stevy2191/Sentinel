//! The finished map: rectangles and lines in pixels. The browser draws it
//! as it is, and [`crate::check`] tests it.

use serde::{Deserialize, Serialize};

use crate::network::Tier;
use crate::plan::Ground;

/// A point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Point {
    /// From the left.
    pub x: i32,
    /// From the top.
    pub y: i32,
}

/// A rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

impl Rect {
    /// A rectangle by its left and top edge and its size.
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    /// Right edge.
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    /// Bottom edge.
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    /// The middle, from left to right.
    pub fn center(&self) -> i32 {
        self.x + self.w / 2
    }
}

/// The frame around a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Frame {
    /// The site; `None` for devices without one.
    pub site: Option<i64>,
    /// The frame.
    pub rect: Rect,
    /// The room for its name. A longer name is shortened.
    pub title: Rect,
}

/// A box: one device, or several that are folded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Node {
    /// The devices: more than one is "+ N more".
    pub devices: Vec<i64>,
    /// Its row.
    pub tier: Tier,
    /// Where it is.
    pub rect: Rect,
}

/// Words on the map that belong to no box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Caption {
    /// The name of a row.
    Tier(Tier),
    /// Above devices that no link was found of.
    NotLinked,
}

/// A caption, and its room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Sign {
    /// What it says.
    pub caption: Caption,
    /// Where it is.
    pub rect: Rect,
}

/// A note, and its room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Noted {
    /// Which one.
    pub id: i64,
    /// Where it is.
    pub rect: Rect,
}

/// A line between two boxes. It stands for every cable between them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Line {
    /// The cables.
    pub links: Vec<i64>,
    /// The boxes at its ends, as places in [`Drawing::nodes`].
    pub from: usize,
    /// The other end.
    pub to: usize,
    /// It only carries traffic when another one fails.
    pub standby: bool,
    /// It keeps two devices of a pair in step.
    pub pair: bool,
    /// From the edge of one box to that of the other, in right angles.
    pub path: Vec<Point>,
    /// Lines with the same number leave the same box together, and share
    /// that part of the way.
    pub trunk: Option<u32>,
    /// The room for its words, on the line itself. Without it there was
    /// none, and the words show when the line is pointed at.
    pub label: Option<Rect>,
}

/// A part of a frame with a name of its own: a tint, without an edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Zoned {
    /// Which one.
    pub id: i64,
    /// Where it is.
    pub rect: Rect,
    /// The room for its name.
    pub title: Rect,
}

/// The slots of a frame, or of what all sites share: where something can be
/// put by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Grid {
    /// Which one.
    pub ground: Ground,
    /// The left edge of the first half column.
    pub x: i32,
    /// How many half columns there are.
    pub units: i32,
    /// Its rows, from the top down.
    pub rows: Vec<GridRow>,
}

/// A row of a [`Grid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GridRow {
    /// Its number.
    pub row: i32,
    /// The top edge of its boxes.
    pub y: i32,
}

/// The finished map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Drawing {
    /// Its size.
    pub width: i32,
    /// Its size.
    pub height: i32,
    /// The site that the others stand around.
    #[serde(default)]
    pub center: Option<i64>,
    /// One frame per site.
    pub frames: Vec<Frame>,
    /// The boxes.
    pub nodes: Vec<Node>,
    /// The lines.
    pub lines: Vec<Line>,
    /// Words that belong to no box, and their room.
    pub captions: Vec<Sign>,
    /// What somebody wrote on it: which note, and its room.
    #[serde(default)]
    pub notes: Vec<Noted>,
    /// Parts with a name.
    #[serde(default)]
    pub zones: Vec<Zoned>,
    /// Where things can be put.
    #[serde(default)]
    pub grids: Vec<Grid>,
    /// How wide a half column is, and how much of the last one stays free
    /// beside a box.
    #[serde(default)]
    pub half: (i32, i32),
    /// Boxes in a grid without any line: what is shown when no map could be
    /// made that keeps every promise.
    pub plain: bool,
}
