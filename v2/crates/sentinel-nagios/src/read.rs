//! From text to definitions: `define host { ... }`, and templates.

use std::collections::{BTreeMap, HashMap, HashSet};

/// A file as given.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// Its name, for messages.
    pub name: &'a str,
    /// What is in it.
    pub text: &'a str,
}

/// Something that could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// File.
    pub file: String,
    /// Line, from 1; 0 for the whole file.
    pub line: usize,
    /// What is wrong.
    pub text: String,
}

/// A definition. Keys are lower case.
#[derive(Debug, Clone, Default)]
pub(crate) struct Definition {
    pub kind: String,
    pub file: usize,
    pub line: usize,
    pub fields: BTreeMap<String, String>,
    /// The lines as written, for time periods: `monday 2 09:00-17:00` has no
    /// single first word.
    pub lines: Vec<String>,
}

/// Everything in the files.
#[derive(Debug, Default)]
pub(crate) struct Read {
    pub files: Vec<String>,
    pub definitions: Vec<Definition>,
    /// `$USER1$` and so on, from `resource.cfg`.
    pub users: HashMap<String, String>,
    pub warnings: Vec<Warning>,
}

/// Directives with two names.
fn known_as(kind: &str, key: &str) -> String {
    match (kind, key) {
        (_, "normal_check_interval") => "check_interval",
        (_, "retry_check_interval") => "retry_interval",
        ("service" | "serviceescalation" | "servicedependency" | "hostdependency", "host") => "host_name",
        (_, "hostgroup" | "hostgroups") if kind != "host" => "hostgroup_name",
        ("host", "host_groups") => "hostgroups",
        ("service", "description") => "service_description",
        ("servicedependency" | "hostdependency", "master_host" | "master_host_name") => "host_name",
        ("servicedependency", "master_description" | "master_service_description") => "service_description",
        ("servicedependency" | "hostdependency", "dependent_host") => "dependent_host_name",
        ("servicedependency", "dependent_description") => "dependent_service_description",
        (_, k) => k,
    }
    .to_owned()
}

/// The text without what follows an unescaped `;`.
fn without_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&';') => {
                chars.next();
                out.push(';');
            }
            ';' => break,
            c => out.push(c),
        }
    }
    out
}

/// Lines with their number; a `\` at the end joins the next one.
fn lines(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut open = false;
    for (n, line) in text.lines().enumerate() {
        let (line, more) = match line.strip_suffix('\\') {
            Some(l) if !l.ends_with('\\') => (l, true),
            _ => (line, false),
        };
        match (open, out.last_mut()) {
            (true, Some(last)) => last.1.push_str(line.trim_start()),
            _ => out.push((n + 1, line.to_owned())),
        }
        open = more;
    }
    out
}

pub(crate) fn read(files: &[Input<'_>]) -> Read {
    let mut r = Read::default();
    for (at, file) in files.iter().enumerate() {
        r.files.push(file.name.to_owned());
        let mut warn = |line: usize, text: &str| {
            r.warnings.push(Warning {
                file: file.name.to_owned(),
                line,
                text: text.to_owned(),
            });
        };
        let mut now: Option<Definition> = None;
        let mut found = false;
        // The first line outside everything; one is enough to say.
        let mut stray = None;
        for (line, text) in lines(file.text) {
            let raw = text.trim_start_matches('\u{feff}').trim();
            if raw.is_empty() || raw.starts_with('#') || raw.starts_with(';') {
                continue;
            }
            let text = without_comment(raw);
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            if let Some(mut d) = now.take() {
                if let Some(rest) = text.strip_prefix('}') {
                    if !rest.trim().is_empty() {
                        warn(line, "Something follows the closing brace; it is left out.");
                    }
                    r.definitions.push(d);
                    continue;
                }
                if text.starts_with("define ") {
                    warn(d.line, "This definition has no closing brace; it is left out.");
                } else {
                    let (key, value) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
                    d.fields.insert(
                        known_as(&d.kind, &key.to_ascii_lowercase()),
                        value.trim().to_owned(),
                    );
                    d.lines.push(text.to_owned());
                    now = Some(d);
                    continue;
                }
            }
            if let Some(rest) = text.strip_prefix("define") {
                found = true;
                let rest = rest.trim();
                let Some(kind) = rest.strip_suffix('{').map(str::trim).filter(|k| !k.is_empty()) else {
                    warn(line, "A definition starts here that cannot be read.");
                    continue;
                };
                now = Some(Definition {
                    kind: kind.to_ascii_lowercase(),
                    file: at,
                    line,
                    ..Definition::default()
                });
            } else if let Some((name, value)) = text.split_once('=') {
                // `resource.cfg`, or a main file such as `nagios.cfg`, whose
                // settings are about Nagios itself.
                found = true;
                let name = name.trim();
                if let Some(user) = name.strip_prefix('$').and_then(|n| n.strip_suffix('$')) {
                    r.users.insert(user.to_ascii_uppercase(), value.trim().to_owned());
                }
            } else {
                stray = stray.or(Some(line));
            }
        }
        if let Some(d) = now {
            warn(d.line, "This definition has no closing brace; it is left out.");
        }
        if !found && !file.text.trim().is_empty() {
            warn(0, "This is not a Nagios configuration file; it is left out.");
        } else if let Some(line) = stray {
            warn(line, "This line is outside any definition; it is left out.");
        }
    }
    resolve(&mut r);
    r
}

/// Fills in what definitions take from templates (`use`), and drops those
/// that are only templates (`register 0`).
fn resolve(r: &mut Read) {
    let mut names: HashMap<(String, String), usize> = HashMap::new();
    for (i, d) in r.definitions.iter().enumerate() {
        if let Some(n) = d.fields.get("name") {
            names.entry((d.kind.clone(), n.clone())).or_insert(i);
        }
    }
    let mut done: HashMap<usize, BTreeMap<String, String>> = HashMap::new();
    let mut warnings = Vec::new();
    for i in 0..r.definitions.len() {
        whole(i, r, &names, &mut done, &mut HashSet::new(), &mut warnings);
    }
    let mut extra: HashMap<usize, Vec<String>> = HashMap::new();
    for (i, d) in r.definitions.iter().enumerate() {
        if d.kind == "timeperiod" && d.fields.contains_key("use") {
            extra.insert(i, inherited_lines(i, r, &names, &mut HashSet::new()));
        }
    }
    let all = std::mem::take(&mut r.definitions);
    r.definitions = all
        .into_iter()
        .enumerate()
        .filter(|(_, d)| d.fields.get("register").is_none_or(|v| v != "0"))
        .map(|(i, mut d)| {
            d.fields = done.remove(&i).unwrap_or_default();
            // `null` takes away what a template gave; a `+` in front only
            // said "add to the template's".
            d.fields.retain(|_, v| v != "null");
            for v in d.fields.values_mut() {
                if let Some(rest) = v.strip_prefix('+') {
                    *v = rest.trim_start().to_owned();
                }
            }
            if let Some(lines) = extra.remove(&i) {
                d.lines = lines;
            }
            d
        })
        .collect();
    r.warnings.extend(warnings);
}

fn templates(d: &Definition) -> Vec<String> {
    d.fields
        .get("use")
        .map(|u| {
            u.split(',')
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn whole(
    i: usize,
    r: &Read,
    names: &HashMap<(String, String), usize>,
    done: &mut HashMap<usize, BTreeMap<String, String>>,
    above: &mut HashSet<usize>,
    warnings: &mut Vec<Warning>,
) -> BTreeMap<String, String> {
    if let Some(f) = done.get(&i) {
        return f.clone();
    }
    let Some(d) = r.definitions.get(i) else {
        return BTreeMap::new();
    };
    let mut fields = d.fields.clone();
    above.insert(i);
    let mut warn = |text: String| {
        warnings.push(Warning {
            file: r.files.get(d.file).cloned().unwrap_or_default(),
            line: d.line,
            text,
        });
    };
    let mut from = Vec::new();
    for t in templates(d) {
        match names.get(&(d.kind.clone(), t.clone())) {
            None => warn(format!(
                "It uses the template {t}, which is in none of the files."
            )),
            Some(t_at) if above.contains(t_at) => warn(format!("The template {t} uses itself.")),
            Some(t_at) => from.push(*t_at),
        }
    }
    for t in from {
        for (key, theirs) in whole(t, r, names, done, above, warnings) {
            if matches!(key.as_str(), "name" | "use" | "register") {
                continue;
            }
            match fields.get_mut(&key) {
                None => {
                    fields.insert(key, theirs);
                }
                Some(ours) if ours.starts_with('+') && theirs != "null" => {
                    // Stays additive when theirs is.
                    let more = theirs.starts_with('+');
                    let joined = format!(
                        "{},{}",
                        ours.trim_start_matches('+').trim(),
                        theirs.trim_start_matches('+').trim()
                    );
                    *ours = if more { format!("+{joined}") } else { joined };
                }
                Some(_) => {}
            }
        }
    }
    above.remove(&i);
    done.insert(i, fields.clone());
    fields
}

/// `Monday  09:00-12:00, 13:00-17:00` in two: the day (or date) in lower
/// case, and the hours.
pub(crate) fn day_and_hours(line: &str) -> (String, &str) {
    // The hours begin at the first word that looks like one.
    let is_hours = |w: &str| {
        w.split_once(':').is_some_and(|(h, m)| {
            (1..=2).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_digit()) && m.contains('-')
        })
    };
    let mut at = line.len();
    let mut from = 0;
    for w in line.split_whitespace() {
        let i = from + line[from..].find(w).unwrap_or(0);
        if is_hours(w) {
            at = i;
            break;
        }
        from = i + w.len();
    }
    let (day, hours) = line.split_at(at);
    let day = day.split_whitespace().collect::<Vec<_>>().join(" ");
    (day.to_ascii_lowercase(), hours)
}

/// A time period's lines: its own win over a template's for the same day.
fn inherited_lines(
    i: usize,
    r: &Read,
    names: &HashMap<(String, String), usize>,
    seen: &mut HashSet<usize>,
) -> Vec<String> {
    let Some(d) = r.definitions.get(i) else {
        return Vec::new();
    };
    let mut out = d.lines.clone();
    if seen.insert(i) {
        for t in templates(d) {
            if let Some(at) = names.get(&(d.kind.clone(), t)) {
                let day = |l: &str| day_and_hours(l).0;
                let have: HashSet<_> = out.iter().map(|l| day(l)).collect();
                out.extend(
                    inherited_lines(*at, r, names, seen)
                        .into_iter()
                        .filter(|l| !have.contains(&day(l))),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Read {
        read(&[Input { name: "a.cfg", text }])
    }

    #[test]
    fn templates_give_what_is_missing() {
        let r = one(
            "define host{\n name base\n register 0\n check_interval 5\n contact_groups admins\n notes x\n}\n\
             define host {\n name sw\n use base\n register 0\n contact_groups +network ; more\n retry_check_interval 1\n}\n\
             # comment\n\
             define host {\n use sw,missing\n host_name core-sw-01\n notes null\n contact_groups +noc\n}\n",
        );
        assert_eq!(r.definitions.len(), 1);
        let f = &r.definitions[0].fields;
        assert_eq!(f["check_interval"], "5");
        assert_eq!(f["retry_interval"], "1");
        assert_eq!(f["contact_groups"], "noc,network,admins");
        assert!(!f.contains_key("notes") && !f.contains_key("register"));
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].text.contains("missing"));
        assert_eq!(r.warnings[0].line, 16);
    }

    #[test]
    fn odd_text_is_told_and_skipped() {
        let r = one(
            "define host {\n host_name a\ndefine host {\n host_name b\\\n1\n notes one\\; two ; three\n}\ndefine x\n",
        );
        assert_eq!(r.definitions.len(), 1);
        assert_eq!(r.definitions[0].fields["host_name"], "b1");
        assert_eq!(r.definitions[0].fields["notes"], "one; two");
        assert_eq!(r.warnings.len(), 2);
        let r = one("hello world");
        assert_eq!(r.warnings[0].line, 0);
        // A template that uses itself does not loop.
        let r = one("define host {\n name a\n use a\n host_name x\n}");
        assert_eq!((r.definitions.len(), r.warnings.len()), (1, 1));
    }

    #[test]
    fn resource_file() {
        let r = one("# paths\n$USER1$=/usr/lib/nagios/plugins\n$USER3$ = pa=ss\n");
        assert_eq!(r.users["USER1"], "/usr/lib/nagios/plugins");
        assert_eq!(r.users["USER3"], "pa=ss");
        assert!(r.warnings.is_empty());
    }
}
