//! Reading MIB files, and what is wrong with them.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use mib_rs::source::{Source, SourceCandidate, SourceOrigin};
use mib_rs::types::{DiagnosticConfig, ReportingLevel, Severity};
use mib_rs::{Loader, Mib, ResolverStrictness};

/// Those that ship, from the IETF and IANA. The three that define the
/// language itself are part of the parser.
const SHIPPED: &[(&str, &str)] = &[
    ("ENTITY-MIB", include_str!("../ietf/ENTITY-MIB.txt")),
    ("ENTITY-SENSOR-MIB", include_str!("../ietf/ENTITY-SENSOR-MIB.txt")),
    ("HCNUM-TC", include_str!("../ietf/HCNUM-TC.txt")),
    ("IANA-ENTITY-MIB", include_str!("../ietf/IANA-ENTITY-MIB.txt")),
    ("IANAifType-MIB", include_str!("../ietf/IANAifType-MIB.txt")),
    ("IF-MIB", include_str!("../ietf/IF-MIB.txt")),
    ("INET-ADDRESS-MIB", include_str!("../ietf/INET-ADDRESS-MIB.txt")),
    (
        "SNMP-FRAMEWORK-MIB",
        include_str!("../ietf/SNMP-FRAMEWORK-MIB.txt"),
    ),
    ("SNMPv2-MIB", include_str!("../ietf/SNMPv2-MIB.txt")),
    ("UPS-MIB", include_str!("../ietf/UPS-MIB.txt")),
    ("UUID-TC-MIB", include_str!("../ietf/UUID-TC-MIB.txt")),
];

/// Problems shown of one module at most.
const PROBLEMS: usize = 50;
/// Brackets inside each other. No real file has more than a handful.
const DEEPEST: usize = 100;
/// Definitions in one file, and in all of them.
const DEFINITIONS: usize = 20_000;
const ALL_DEFINITIONS: usize = 300_000;
/// Numbers in an OID: SNMP allows no more. A chain of definitions, each
/// below the one before, would fill the memory otherwise.
const LONGEST: usize = 128;
/// The parser follows definitions that build on each other by calling
/// itself, so its stack grows with them. It is only set aside, not used.
const STACK_OF_ONE: usize = 1 << 10;

/// A file of the library.
#[derive(Debug, Clone)]
pub struct Text {
    /// What the file is called.
    pub file: String,
    /// The modules in it ([`modules_in`]).
    pub modules: Vec<String>,
    /// Its content.
    pub text: Arc<str>,
}

/// The library could not be read.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ReadError(String);

/// A module of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    /// Its name.
    pub name: String,
    /// It came with Sentinel.
    pub shipped: bool,
    /// Values that a device can be asked for.
    pub values: usize,
    /// Traps.
    pub traps: usize,
    /// Modules that it needs and that are not there. Some of its values
    /// have no place in the tree then.
    pub missing: Vec<String>,
}

/// Something in a file that is not as it should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The module.
    pub module: String,
    /// Line, from 1.
    pub line: Option<u32>,
    /// What it is.
    pub text: String,
    /// Something is likely to be missing for it.
    pub serious: bool,
}

/// Every module that can be looked up.
#[derive(Debug)]
pub struct Mibs {
    pub(crate) mib: Mib,
}

/// The content as text. Old files are not UTF-8; `Err` for what is no text.
pub fn text(content: &[u8]) -> Result<String, ReadError> {
    let content = content.strip_prefix(b"\xef\xbb\xbf").unwrap_or(content);
    if content.contains(&0) {
        return Err(ReadError("This is not a text file.".to_owned()));
    }
    Ok(match std::str::from_utf8(content) {
        Ok(s) => s.to_owned(),
        Err(_) => content.iter().map(|b| char::from(*b)).collect(),
    })
}

/// The file without its comments and quoted texts.
fn without_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quoted = false;
    for line in text.lines() {
        let mut rest = line;
        loop {
            if quoted {
                let Some(end) = rest.find('"') else { break };
                quoted = false;
                rest = &rest[end + 1..];
            }
            let quote = rest.find('"').unwrap_or(rest.len());
            if let Some(comment) = rest.find("--").filter(|c| *c < quote) {
                out.push_str(&rest[..comment]);
                break;
            }
            out.push_str(&rest[..quote]);
            if quote == rest.len() {
                break;
            }
            quoted = true;
            rest = &rest[quote + 1..];
        }
        out.push('\n');
    }
    out
}

/// The modules that a file defines, in its order; `Err` when there are none.
pub fn modules_in(text: &str) -> Result<Vec<String>, ReadError> {
    let none = || ReadError("There is no MIB in this file.".to_owned());
    let code = without_text(text);
    let mut depth = 0_usize;
    for c in code.chars() {
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > DEEPEST {
            return Err(ReadError(
                "It has too many brackets inside each other.".to_owned(),
            ));
        }
    }
    let mut names: Vec<String> = Vec::new();
    // `NAME DEFINITIONS ::= BEGIN`, in old files with a number after the name.
    for (at, _) in code.match_indices("DEFINITIONS") {
        let mut before = code[..at].trim_end();
        if before.ends_with('}') {
            before = before.rfind('{').map_or("", |open| before[..open].trim_end());
        }
        let name = before.split_whitespace().next_back().unwrap_or_default();
        let fits = name.starts_with(|c: char| c.is_ascii_uppercase())
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if fits && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    if names.is_empty() {
        return Err(none());
    }
    if code.matches("::=").count() > DEFINITIONS {
        return Err(ReadError(format!("It has more than {DEFINITIONS} definitions.")));
    }
    if !numbers_fit(&code) {
        return Err(ReadError(format!("It has OIDs of more than {LONGEST} numbers.")));
    }
    Ok(names)
}

/// Whether no OID gets too long, as far as this file tells.
fn numbers_fit(code: &str) -> bool {
    let words: Vec<&str> = code
        .split_inclusive(|c: char| c.is_whitespace() || "{}(),;".contains(c))
        .flat_map(|w| {
            let end = w.char_indices().next_back().map_or(0, |(i, _)| i);
            let (word, last) = w.split_at(end);
            if last.starts_with(|c: char| c.is_whitespace() || "{}(),;".contains(c)) {
                [word, last.trim()]
            } else {
                [w, ""]
            }
        })
        .filter(|w| !w.is_empty())
        .collect();
    // Each name with the one it is below, and how many numbers it adds.
    let mut below: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    let mut name = "";
    for (i, w) in words.iter().enumerate() {
        let next = |n: usize| words.get(i + n).copied().unwrap_or_default();
        let kind = next(1);
        if ["-TYPE", "-IDENTITY", "-GROUP", "-COMPLIANCE", "-CAPABILITIES"]
            .iter()
            .any(|k| kind.ends_with(k))
            || (kind == "OBJECT" && next(2) == "IDENTIFIER")
        {
            name = w;
        }
        if *w == "::=" && kind == "{" {
            let inside = words.iter().skip(i + 2).take_while(|w| **w != "}");
            below.insert(name, (next(2), inside.count()));
        }
    }
    below.values().all(|(parent, own)| {
        let (mut parent, mut length) = (*parent, *own);
        // Ends for a circle too: every step adds at least one.
        while length <= LONGEST {
            let Some((up, n)) = below.get(parent) else {
                return true;
            };
            parent = up;
            length += (*n).max(1);
        }
        false
    })
}

/// Whether a module comes with Sentinel.
pub fn shipped(module: &str) -> bool {
    const LANGUAGE: [&str; 7] = [
        "SNMPv2-SMI",
        "SNMPv2-TC",
        "SNMPv2-CONF",
        "RFC1065-SMI",
        "RFC1155-SMI",
        "RFC-1212",
        "RFC-1215",
    ];
    SHIPPED.iter().any(|(n, _)| *n == module) || LANGUAGE.contains(&module)
}

/// The library as the parser wants it.
struct Files {
    files: Vec<(String, Arc<[u8]>)>,
    by_module: BTreeMap<String, usize>,
}

impl Files {
    fn new(own: &[Text]) -> Self {
        let mut out = Self {
            files: Vec::new(),
            by_module: BTreeMap::new(),
        };
        for (name, text) in SHIPPED {
            out.add((*name).to_owned(), text, &[(*name).to_owned()]);
        }
        for t in own {
            out.add(t.file.clone(), &t.text, &t.modules);
        }
        out
    }

    fn add(&mut self, file: String, text: &str, modules: &[String]) {
        for m in modules {
            // The first one stays: what ships cannot be changed by an upload.
            self.by_module.entry(m.clone()).or_insert(self.files.len());
        }
        self.files.push((file, Arc::from(text.as_bytes())));
    }
}

impl Source for Files {
    fn find(&self, name: &str) -> io::Result<Option<SourceCandidate>> {
        let Some(i) = self.by_module.get(name) else {
            return Ok(None);
        };
        Ok(self.files.get(*i).map(|(file, bytes)| {
            // Two files may have the same name.
            let id = format!("{i}:{file}");
            SourceCandidate::new(
                id.clone(),
                SourceOrigin::memory(id),
                file.clone(),
                Arc::clone(bytes),
            )
        }))
    }

    fn list_modules(&self) -> io::Result<Vec<String>> {
        Ok(self.by_module.keys().cloned().collect())
    }
}

impl Mibs {
    /// Reads all modules: those that ship and `own`. It takes as long as it
    /// takes: the caller keeps it off the main threads.
    pub fn read(own: &[Text]) -> Result<Self, ReadError> {
        let definitions: usize = own.iter().map(|t| t.text.matches("::=").count()).sum();
        if definitions > ALL_DEFINITIONS {
            return Err(ReadError(format!(
                "All MIB files together have more than {ALL_DEFINITIONS} definitions."
            )));
        }
        let files = Files::new(own);
        let broke = || ReadError("The MIB files cannot be read together.".to_owned());
        std::thread::Builder::new()
            .name("mibs".to_owned())
            .stack_size((16 << 20) + definitions * STACK_OF_ONE)
            .spawn(move || Self::load(files))
            .map_err(|e| ReadError(e.to_string()))?
            .join()
            .map_err(|_| broke())?
    }

    fn load(files: Files) -> Result<Self, ReadError> {
        let mib = Loader::new()
            .source(Box::new(files))
            // Vendors write carelessly; what can be understood is used.
            .resolver_strictness(ResolverStrictness::Permissive)
            .diagnostic_config(DiagnosticConfig {
                reporting: ReportingLevel::Default,
                fail_at: Severity::Fatal,
                ..DiagnosticConfig::default()
            })
            .parallelism(1)
            .load()
            .map_err(|e| ReadError(e.to_string()))?;
        Ok(Self { mib })
    }

    /// Every module, by name.
    pub fn modules(&self) -> Vec<Module> {
        let mut traps: BTreeMap<&str, usize> = BTreeMap::new();
        for n in self.mib.notifications() {
            if let Some(m) = n.module() {
                *traps.entry(m.name()).or_default() += 1;
            }
        }
        let mut out: Vec<Module> = self
            .mib
            .modules()
            .map(|m| {
                let mut missing: Vec<String> = m
                    .imports()
                    .iter()
                    .filter(|i| self.mib.module(&i.module).is_none())
                    // Old names of modules that are there.
                    .filter(|i| i.symbols.iter().any(|s| m.import_source(&s.name).is_none()))
                    .map(|i| i.module.clone())
                    .collect();
                missing.sort();
                missing.dedup();
                Module {
                    name: m.name().to_owned(),
                    shipped: shipped(m.name()),
                    values: m.objects().filter(|o| crate::tree::readable(*o)).count(),
                    traps: traps.get(m.name()).copied().unwrap_or_default(),
                    missing,
                }
            })
            .collect();
        out.sort_by_key(|m| m.name.to_lowercase());
        out
    }

    /// What is wrong in these modules, the serious things first.
    pub fn problems(&self, modules: &[String]) -> Vec<Problem> {
        let report = self.mib.diagnostic_report();
        let mut out: Vec<Problem> = report
            .iter()
            .filter_map(|e| {
                let d = e.diagnostic();
                let module = d.module.clone().filter(|m| modules.contains(m))?;
                let at = e.byte_positions().ok().flatten();
                Some(Problem {
                    module,
                    line: at.map(|(from, _)| from.line().saturating_add(1)),
                    text: d.message.chars().take(300).collect(),
                    serious: d.severity.at_least(Severity::Error)
                        // A range that is too wide loses nothing.
                        && matches!(d.code.phase(), "lexer" | "parser"),
                })
            })
            .collect();
        out.sort_by_key(|p| (!p.serious, p.line));
        out.dedup();
        out.truncate(PROBLEMS);
        out
    }
}
