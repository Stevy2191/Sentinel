use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A finished page of words and figures: the same for the screen, PDF and Word.
/// Every time in it is already written out in the report's time zone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Document {
    /// Its name, at the top of the first page.
    pub title: String,
    /// What it covers, below the name.
    pub subtitle: String,
    /// Small facts beside the name: who made it, when, version.
    pub about: Vec<Fact>,
    /// How it looks.
    pub look: Look,
    /// Its parts, in order.
    pub sections: Vec<Section>,
}

/// A name and what it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Fact {
    /// What it is about.
    pub label: String,
    /// What it says.
    pub value: String,
}

/// How a report looks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
#[schema(as = PaperLook)]
pub struct Look {
    /// The organization's name, beside its logo.
    pub organization: String,
    /// Its accent color, as `#rrggbb`.
    pub color: String,
    /// Paper size.
    pub paper: Paper,
    /// A line at the foot of every page.
    pub footer: String,
    /// With the logo, when there is one.
    pub logo: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            organization: String::new(),
            color: "#1f5a73".to_owned(),
            paper: Paper::Letter,
            footer: String::new(),
            logo: true,
        }
    }
}

/// Paper size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    /// US Letter.
    #[default]
    Letter,
    /// A4.
    A4,
}

/// A part of a report under a heading of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = ReportSection)]
pub struct Section {
    /// Which part of the report's settings made it.
    pub id: String,
    /// What kind of part it is.
    pub kind: String,
    /// Its heading; empty for none.
    pub title: String,
    /// Begins on a new page.
    #[serde(default)]
    pub new_page: bool,
    /// What it shows.
    pub blocks: Vec<Block>,
}

/// One thing in a section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    /// What a person wrote. Lines that begin with `- ` are a list.
    Words {
        /// The words; empty while nobody wrote any.
        text: String,
    },
    /// Large figures side by side.
    Figures {
        /// The figures.
        items: Vec<Figure>,
    },
    /// A table.
    Table {
        /// Its columns.
        columns: Vec<Column>,
        /// Its rows, each as long as `columns`.
        rows: Vec<Vec<Cell>>,
    },
    /// A bar per row, longest first or in the order of time.
    Bars {
        /// The rows.
        items: Vec<Bar>,
    },
    /// Columns side by side over time.
    Columns {
        /// The columns.
        items: Vec<Bar>,
    },
    /// A row of days for each of several things.
    Days {
        /// The first day, as written under the row.
        from: String,
        /// The last day.
        to: String,
        /// The rows.
        items: Vec<DayRow>,
    },
    /// A line over time, with the trouble marked.
    Line {
        /// What is measured, with its unit.
        label: String,
        /// Time (0 to 1) and value; a gap where there is no value.
        points: Vec<(f64, Option<f64>)>,
        /// The top of the scale and how it is written.
        top: f64,
        /// `top` in words.
        top_text: String,
        /// The bottom of the scale; below zero for values that can be.
        #[serde(default)]
        low: f64,
        /// `low` in words.
        #[serde(default = "zero")]
        low_text: String,
        /// Limits, drawn across.
        #[serde(default)]
        limits: Vec<Limit>,
        /// When it began and ended (0 to 1).
        trouble: (f64, f64),
        /// Words under the line, with their place (0 to 1).
        ticks: Vec<(f64, String)>,
    },
    /// Says that there is nothing to show.
    Nothing {
        /// In words.
        text: String,
    },
}

fn zero() -> String {
    "0".to_owned()
}

/// A limit in a chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = ReportLimit)]
pub struct Limit {
    /// Where, on the scale of the chart.
    pub at: f64,
    /// In words: `10 %`.
    pub text: String,
}

/// One large figure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Figure {
    /// What it is.
    pub label: String,
    /// The figure.
    pub value: String,
    /// One short line below it.
    #[serde(default)]
    pub note: String,
}

/// A column of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Column {
    /// Its heading.
    pub title: String,
    /// Its share of the width; 0 for as wide as what is in it.
    #[serde(default)]
    pub share: u8,
    /// Set at the right, for numbers.
    #[serde(default)]
    pub right: bool,
}

/// A cell of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Cell {
    /// What it says.
    pub text: String,
    /// A smaller line below it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// How it stands out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
}

/// How something stands out; always next to a word that says the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// The name of the row.
    Strong,
    /// Less important.
    Quiet,
    /// Good.
    Good,
    /// Needs a look.
    Warn,
    /// Bad.
    Bad,
}

/// A bar.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Bar {
    /// What it stands for.
    pub label: String,
    /// How long it is.
    pub value: f64,
    /// Its value in words.
    pub shown: String,
}

/// A row of days.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DayRow {
    /// What it is about.
    pub label: String,
    /// The figure at its end.
    pub shown: String,
    /// Whether that figure misses its target.
    #[serde(default)]
    pub missed: bool,
    /// One letter per day: `u` up, `s` a short outage, `d` down for longer, `n` not watched.
    pub days: String,
}
