//! Reads a list of hosts to add (phase 4, E6): one address, name or small
//! range on each line, or a table from a spreadsheet. It only reads: what is
//! wrong with a line is said beside it. Developer notes:
//! `v2/docs/dev/discovery.md`; user-facing: `v2/help/add-several.md`.

use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::discovery::ranges::{Ranges, Wrong};

/// Most hosts in one list.
pub const MOST: usize = 500;
/// Most addresses in one range.
const MOST_IN_RANGE: u32 = 256;

/// One host to add.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    /// Its line, from 1.
    pub line: usize,
    /// Its name, if the list has one.
    pub name: Option<String>,
    /// Its address, or ...
    pub address: Option<String>,
    /// ... its DNS name, or both.
    pub dns_name: Option<String>,
    /// The site, as written.
    pub site: Option<String>,
    /// Labels.
    pub labels: BTreeMap<String, String>,
    /// What is wrong with it.
    pub error: Option<String>,
}

/// What a column is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Address,
    Dns,
    Site,
    Labels,
    Other,
}

/// By the words people and the export of Hosts use.
fn column(heading: &str) -> Column {
    let plain: String = heading
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    match plain.as_str() {
        "name" | "host" | "hostname" | "device" | "devicename" => Column::Name,
        "address" | "ip" | "ipaddress" | "ipv4" | "ipv4address" => Column::Address,
        "dnsname" | "dns" | "fqdn" => Column::Dns,
        "site" | "location" | "folder" => Column::Site,
        "labels" | "label" => Column::Labels,
        _ => Column::Other,
    }
}

/// The cells of a table (RFC 4180), each row with its line. `by` is what is
/// between them.
fn table(text: &str, by: char) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let (mut quoted, mut line, mut start) = (false, 1, 1);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                out.push((start, std::mem::take(&mut row)));
                line += 1;
                start = line;
            }
            c if c == by && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            c => {
                if c == '\n' {
                    line += 1;
                }
                cell.push(c);
            }
        }
    }
    row.push(cell);
    out.push((start, row));
    for (_, row) in &mut out {
        for cell in row {
            // Our export puts one before what a spreadsheet would run.
            let t = cell.trim();
            let t = t
                .strip_prefix('\'')
                .filter(|r| r.starts_with(['=', '+', '-', '@']))
                .unwrap_or(t);
            *cell = t.to_owned();
        }
    }
    out.retain(|(_, row)| row.iter().any(|c| !c.is_empty()));
    out
}

/// `role:core rack:B2`, also with commas or semicolons between. A word
/// without a colon belongs to the value before it: `os:Windows Server`.
fn labels(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in text.split([',', ';']) {
        let mut fresh = true;
        for word in part.split_whitespace() {
            match (word.split_once([':', '=']), pairs.last_mut()) {
                (Some((k, v)), _) if !k.is_empty() => pairs.push((k.to_owned(), v.to_owned())),
                (_, Some((_, v))) if !fresh => {
                    v.push(' ');
                    v.push_str(word);
                }
                _ => return Err(format!("{word}: write labels like role:core.")),
            }
            fresh = false;
        }
    }
    let mut out = BTreeMap::new();
    for (k, v) in pairs {
        let (k, v) = crate::labels::check_label(&k, &v).map_err(|e| e.to_string())?;
        if out.insert(k.clone(), v).is_some() {
            return Err(format!("The label {k} is there twice."));
        }
    }
    Ok(out)
}

fn is_range(text: &str) -> bool {
    let first = text.split(['/', '-']).next().unwrap_or_default();
    first.len() < text.len() && first.trim().parse::<IpAddr>().is_ok()
}

fn is_dns_name(text: &str) -> bool {
    text.len() <= 253
        && text.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// Fills in where a host is, from what was typed. A range makes several.
fn targets(at: &Line, text: &str) -> Vec<Line> {
    // A link counts as the host in it.
    let text = text.split_once("://").map_or(text, |(_, rest)| {
        rest.split(['/', ':']).next().unwrap_or_default()
    });
    let wrong = |why: String| {
        vec![Line {
            error: Some(why),
            ..at.clone()
        }]
    };
    if let Ok(ip) = text.parse::<IpAddr>() {
        return vec![Line {
            address: Some(ip.to_string()),
            ..at.clone()
        }];
    }
    if is_range(text) {
        return match Ranges::read(&[text.to_owned()], &[]) {
            Err(Wrong::Ranges(why) | Wrong::Exclusions(why)) => wrong(why),
            Ok(r) if r.len() > MOST_IN_RANGE => wrong(format!(
                "{text} has {} addresses; at most {MOST_IN_RANGE} here. Scan it as a subnet instead.",
                r.len()
            )),
            Ok(r) if r.len() > 1 && at.name.is_some() => {
                wrong(format!("{text}: one name cannot be for {} hosts.", r.len()))
            }
            Ok(r) => r
                .from(0, MOST_IN_RANGE as usize)
                .into_iter()
                .map(|a| Line {
                    address: Some(a.to_string()),
                    ..at.clone()
                })
                .collect(),
        };
    }
    let numbers = text.chars().all(|c| c.is_ascii_digit() || c == '.');
    if numbers || !is_dns_name(text) {
        return wrong(format!("{text} is neither an address nor a name."));
    }
    vec![Line {
        dns_name: Some(text.to_owned()),
        ..at.clone()
    }]
}

/// The cells of a list or a table that was typed, pasted or uploaded, each row
/// with its line. Rows that start with `#` are left out.
pub fn rows(text: &str) -> Vec<(usize, Vec<String>)> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .unwrap_or_default();
    let by = ['\t', ';', ',']
        .into_iter()
        .max_by_key(|c| first.matches(*c).count())
        .unwrap_or(',');
    let mut rows = table(text, by);
    rows.retain(|(_, r)| !r.first().is_some_and(|c| c.starts_with('#')));
    rows
}

/// Reads a list. Says what is wrong when there is nothing to read or too much.
pub fn read(text: &str) -> Result<Vec<Line>, String> {
    read_most(text, MOST)
}

/// [`read`], with another limit.
pub fn read_most(text: &str, most: usize) -> Result<Vec<Line>, String> {
    let mut rows = rows(text);
    let Some((_, first)) = rows.first() else {
        return Err("Enter at least one address or name.".to_owned());
    };
    let heads: Vec<Column> = first.iter().map(|c| column(c)).collect();
    let wide = rows.iter().any(|(_, r)| r.len() > 1);
    let headed = heads.iter().any(|c| matches!(c, Column::Address | Column::Dns))
        || (wide && heads.contains(&Column::Name));
    let columns = if headed {
        rows.remove(0);
        heads
    } else {
        // As in the template, or with the address first.
        let ip_first = first
            .first()
            .is_some_and(|c| c.parse::<IpAddr>().is_ok() || is_range(c));
        match (wide, ip_first) {
            (false, _) => vec![Column::Address],
            (true, true) => vec![Column::Address, Column::Name, Column::Site, Column::Labels],
            (true, false) => vec![Column::Name, Column::Address, Column::Site, Column::Labels],
        }
    };
    let mut out = Vec::new();
    for (line, row) in rows {
        let cell = |c: Column| {
            let of = columns
                .iter()
                .zip(&row)
                .filter(|(k, v)| **k == c && !v.is_empty());
            of.map(|(_, v)| v.clone()).next()
        };
        let mut at = Line {
            line,
            name: cell(Column::Name),
            site: cell(Column::Site),
            ..Line::default()
        };
        match labels(&cell(Column::Labels).unwrap_or_default()) {
            Ok(l) => at.labels = l,
            Err(why) => at.error = Some(why),
        }
        if at.error.is_some() {
            out.push(at);
            continue;
        }
        let (address, dns) = (cell(Column::Address), cell(Column::Dns));
        // A name alone is where it is, too.
        let Some(to) = address
            .clone()
            .or_else(|| dns.clone())
            .or_else(|| at.name.clone())
        else {
            at.error = Some("It has neither an address nor a name.".to_owned());
            out.push(at);
            continue;
        };
        let mut made = targets(&at, &to);
        if let (Some(_), Some(d), [one]) = (&address, &dns, made.as_mut_slice()) {
            one.dns_name = Some(d.clone());
        }
        out.extend(made);
        if out.len() > most {
            return Err(format!("These are more than {most} hosts. Add them in parts."));
        }
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for l in out.iter_mut().filter(|l| l.error.is_none()) {
        let Some(at) = l.address.clone().or_else(|| l.dns_name.clone()) else {
            continue;
        };
        match seen.get(&at.to_lowercase()) {
            Some(n) => l.error = Some(format!("{at} is on line {n} already.")),
            None => {
                seen.insert(at.to_lowercase(), l.line);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `name address dns site labels` of each, or what is wrong.
    fn lines(text: &str) -> Vec<String> {
        let or = |t: Option<String>| t.unwrap_or_else(|| "-".to_owned());
        read(text)
            .expect("a list")
            .into_iter()
            .map(|l| match l.error {
                Some(e) => format!("{}: {e}", l.line),
                None => {
                    let labels: Vec<String> = l.labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    [
                        or(l.name),
                        or(l.address),
                        or(l.dns_name),
                        or(l.site),
                        labels.join("|"),
                    ]
                    .join(" ")
                    .trim_end()
                    .to_owned()
                }
            })
            .collect()
    }

    #[test]
    fn one_on_each_line() {
        assert_eq!(
            lines(
                "10.20.0.1\n\n# the annex\ncore-sw-02\n10.20.1.10-12\nhttps://nas.example.org:5001/x\n10.20.0.1\n10.20.0\nweb_1.example.org"
            ),
            [
                "- 10.20.0.1 - -",
                "- - core-sw-02 -",
                "- 10.20.1.10 - -",
                "- 10.20.1.11 - -",
                "- 10.20.1.12 - -",
                "- - nas.example.org -",
                "7: 10.20.0.1 is on line 1 already.",
                "8: 10.20.0 is neither an address nor a name.",
                "- - web_1.example.org -",
            ]
        );
        assert!(lines("10.20.0.0/16")[0].contains("Scan it as a subnet"));
        assert!(read(" \n# nothing").is_err());
        assert_eq!(read("10.20.0.0/24\n10.20.1.0/25").expect("fits").len(), 380);
        assert!(read("10.20.0.0/24\n10.20.1.0/24\n10.20.2.0/24").is_err());
    }

    #[test]
    fn a_table_from_a_spreadsheet() {
        assert_eq!(
            lines(
                "\u{feff}Name;IP address;Site;Labels;Notes\r\n\
                 core-sw-01;10.20.0.1;HQ;role:core rack:B2;x\r\n\
                 \"Switch; upstairs\";10.20.0.2;\"HQ\nupstairs\";os:Windows Server;\r\n\
                 a;b c;;;\r\n;;HQ;;\r\nbad;10.20.0.9;;core;\r\n"
            ),
            [
                "core-sw-01 10.20.0.1 - HQ rack=B2|role=core",
                "Switch; upstairs 10.20.0.2 - HQ\nupstairs os=Windows Server",
                "5: b c is neither an address nor a name.",
                "6: It has neither an address nor a name.",
                "7: core: write labels like role:core.",
            ]
        );
    }

    #[test]
    fn columns_without_a_heading() {
        assert_eq!(
            lines("core-sw-01,10.20.0.1,HQ\nsrv-01,srv-01.example.org,"),
            ["core-sw-01 10.20.0.1 - HQ", "srv-01 - srv-01.example.org -"]
        );
        assert_eq!(lines("10.20.0.1\tcore-sw-01"), ["core-sw-01 10.20.0.1 - -"]);
        assert_eq!(
            lines("rack 4,10.20.0.8/29"),
            ["1: 10.20.0.8/29: one name cannot be for 6 hosts."]
        );
    }

    /// What Hosts exports can be read back.
    #[test]
    fn our_own_export() {
        assert_eq!(
            lines(
                "Host,State,Address,DNS name,Site,Labels\r\n\
                 \"'=x\",up,10.20.0.1,sw.example.org,HQ,model:EX-1 os:IOS XE vendor:Cisco\r\n"
            ),
            ["=x 10.20.0.1 sw.example.org HQ model=EX-1|os=IOS XE|vendor=Cisco"]
        );
    }
}
