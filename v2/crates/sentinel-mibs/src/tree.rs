//! Looking things up: by number, by name, and level by level.

use mib_rs::Oid;
use mib_rs::mib::display_hint::HexCase;
use mib_rs::mib::{Node, Object};
use mib_rs::types::{Access, BaseType};

use crate::Mibs;

/// What something in the tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A level that only holds others.
    Folder,
    /// A single value.
    Value,
    /// A table.
    Table,
    /// The rows of a table.
    Row,
    /// A value of each row.
    Column,
    /// A trap.
    Trap,
}

/// Something in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its number.
    pub oid: String,
    /// Its name; the last number where it has none.
    pub name: String,
    /// The module that defines it.
    pub module: Option<String>,
    /// What it is.
    pub kind: Kind,
    /// What is below it.
    pub children: usize,
    /// A device can be asked for it.
    pub readable: bool,
    /// It is a setting: a device lets it be changed.
    pub writable: bool,
    /// Digits behind the point: 1 when `123` means 12.3.
    pub decimals: u8,
    /// The type as the file calls it.
    pub type_name: String,
    /// What it is a kind of, such as `Integer32`, `Counter64` or
    /// `OCTET STRING`.
    pub base: String,
    /// Its unit.
    pub units: String,
    /// What numbers mean.
    pub words: Vec<(i64, String)>,
    /// What tells the rows of its table apart.
    pub index: Vec<String>,
    /// What the file says about it.
    pub description: String,
}

/// What a number from a device is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    /// The module.
    pub module: Option<String>,
    /// The name.
    pub name: String,
    /// What follows: which row, or 0 for a single value.
    pub row: Vec<u32>,
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(m) = &self.module {
            write!(f, "{m}::")?;
        }
        write!(f, "{}", self.name)?;
        self.row.iter().try_for_each(|n| write!(f, ".{n}"))
    }
}

/// Whether a device can be asked for it.
pub(crate) fn readable(o: Object<'_>) -> bool {
    let access = matches!(
        o.access(),
        Access::ReadOnly | Access::ReadWrite | Access::ReadCreate
    );
    access && (o.is_scalar() || o.is_column())
}

fn name(n: Node<'_>) -> String {
    if n.name().is_empty() {
        n.arc().to_string()
    } else {
        n.name().to_owned()
    }
}

fn entry(n: Node<'_>) -> Entry {
    let object = n.object();
    let ty = object.and_then(|o| o.ty());
    let kind = match object {
        Some(o) if o.is_table() => Kind::Table,
        Some(o) if o.is_row() => Kind::Row,
        Some(o) if o.is_column() => Kind::Column,
        Some(o) if o.is_scalar() => Kind::Value,
        _ if n.notification().is_some() => Kind::Trap,
        _ => Kind::Folder,
    };
    let has_type = matches!(kind, Kind::Value | Kind::Column);
    let base = ty.filter(|_| has_type).map(|t| t.effective_base());
    let named = object.map(|o| {
        let enums = o.effective_enums();
        if enums.is_empty() {
            o.effective_bits()
        } else {
            enums
        }
    });
    let mut described = n.description();
    if let (Some(o), "") = (object, described) {
        described = o.description();
    }
    if let (Some(t), "") = (n.notification(), described) {
        described = t.description();
    }
    Entry {
        oid: n.oid().to_string(),
        name: name(n),
        module: n.module().map(|m| m.name().to_owned()),
        kind,
        children: n.children().count(),
        readable: object.is_some_and(readable),
        writable: object.is_some_and(|o| matches!(o.access(), Access::ReadWrite | Access::ReadCreate)),
        decimals: object.map_or(0, decimals),
        type_name: ty
            .filter(|_| has_type)
            .map(|t| t.name())
            .filter(|t| !t.is_empty())
            .map_or_else(
                || base.map(|b| b.to_string()).unwrap_or_default(),
                ToOwned::to_owned,
            ),
        base: base.map(|b| b.to_string()).unwrap_or_default(),
        units: object.map(|o| o.units().to_owned()).unwrap_or_default(),
        words: named
            .unwrap_or_default()
            .iter()
            .take(500)
            .map(|v| (v.value, v.label.clone()))
            .collect(),
        index: object
            .and_then(|o| if o.is_row() { Some(o) } else { o.row() })
            .map(|r| r.effective_indexes().map(|i| i.name().to_owned()).collect())
            .unwrap_or_default(),
        description: plain(described),
    }
}

/// Digits behind the point, out of a hint such as `d-1`.
fn decimals(o: Object<'_>) -> u8 {
    let digits = o.effective_display_hint().strip_prefix("d-");
    digits
        .and_then(|n| n.parse().ok())
        .filter(|n| *n <= 9)
        .unwrap_or(0)
}

/// A description without the indentation of the file.
fn plain(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let all = lines.join("\n");
    all.trim().chars().take(4000).collect()
}

fn number(oid: &[u32]) -> Oid {
    Oid::from(oid)
}

/// The parser cuts a DISPLAY-HINT by bytes and panics when it is not ASCII,
/// which no real one is.
fn plain_hint(o: Object<'_>) -> Option<Object<'_>> {
    o.effective_display_hint().is_ascii().then_some(o)
}

impl Mibs {
    fn node(&self, oid: &[u32]) -> Option<Node<'_>> {
        if oid.is_empty() {
            return Some(self.mib.root_node());
        }
        self.mib.exact_node_by_oid(&number(oid))
    }

    /// What is exactly at a number. The top of the tree for an empty one.
    pub fn entry(&self, oid: &[u32]) -> Option<Entry> {
        self.node(oid).map(entry)
    }

    /// What a number that a device gave is, or belongs to.
    pub fn entry_of(&self, oid: &[u32]) -> Option<Entry> {
        let n = self.mib.lookup_instance(&number(oid)).node();
        n.object().map(|_| entry(n))
    }

    /// What is directly below a number.
    pub fn children(&self, oid: &[u32]) -> Vec<Entry> {
        let below = self.node(oid).into_iter().flat_map(|n| n.children());
        below.map(entry).collect()
    }

    /// The number of a name: `ifDescr`, `IF-MIB::ifDescr` or `ifDescr.7`.
    /// Numbers stay what they are.
    pub fn number(&self, name: &str) -> Option<Vec<u32>> {
        let oid = self.mib.resolve_oid(name.trim()).ok()?;
        Some(oid.to_vec())
    }

    /// Things with this in their name, those that begin with it first.
    pub fn search(&self, text: &str, max: usize) -> Vec<Entry> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(bool, String, Node<'_>)> = self
            .mib
            .nodes()
            .filter_map(|n| {
                let at = n.name().to_lowercase().find(&text)?;
                Some((at > 0, n.name().to_lowercase(), n))
            })
            .collect();
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        found.into_iter().take(max).map(|(_, _, n)| entry(n)).collect()
    }

    /// Everything of a module that a device can be asked for, then its
    /// traps, each in the order of the tree.
    pub fn of_module(&self, module: &str) -> (Vec<Entry>, Vec<Entry>) {
        let Some(m) = self.mib.module(module) else {
            return (Vec::new(), Vec::new());
        };
        let mut values: Vec<Node<'_>> = m
            .objects()
            .filter(|o| readable(*o))
            .filter_map(|o| o.node())
            .collect();
        values.sort_by(|a, b| a.oid().cmp(b.oid()));
        let mut traps: Vec<Node<'_>> = self
            .mib
            .notifications()
            .filter(|n| n.module().is_some_and(|t| t.name() == module))
            .filter_map(|n| n.node())
            .collect();
        traps.sort_by(|a, b| a.oid().cmp(b.oid()));
        let all = |v: Vec<Node<'_>>| v.into_iter().map(entry).collect();
        (all(values), all(traps))
    }

    /// What a number that a device gave is called.
    pub fn name(&self, oid: &[u32]) -> Name {
        let oid = number(oid);
        let found = self.mib.lookup_instance(&oid);
        let n = found.node();
        Name {
            module: n.module().map(|m| m.name().to_owned()),
            name: name(n),
            row: found.suffix().to_vec(),
        }
    }

    fn object_of(&self, oid: &[u32]) -> Option<Object<'_>> {
        self.mib.lookup_instance(&number(oid)).node().object()
    }

    /// A whole number as its MIB wants it shown: a word, or with its decimals.
    /// `None` when the MIB says nothing about it.
    pub fn show_number(&self, oid: &[u32], value: i64) -> Option<String> {
        let o = self.object_of(oid)?;
        if let Some(w) = o.effective_enums().iter().find(|w| w.value == value) {
            return Some(format!("{} ({value})", w.label));
        }
        plain_hint(o)?.format_integer(value, HexCase::Lower)
    }

    /// Text or bytes as their MIB wants them shown.
    pub fn show_bytes(&self, oid: &[u32], value: &[u8]) -> Option<String> {
        let o = self.object_of(oid)?;
        if o.ty().is_some_and(|t| t.effective_base() == BaseType::Bits) {
            let set = o.effective_bits().iter().filter(|b| {
                usize::try_from(b.value)
                    .is_ok_and(|n| value.get(n / 8).is_some_and(|byte| byte & (0x80 >> (n % 8)) != 0))
            });
            return Some(set.map(|b| b.label.as_str()).collect::<Vec<_>>().join(", "));
        }
        plain_hint(o)?.format_octets(value, HexCase::Lower)
    }
}
