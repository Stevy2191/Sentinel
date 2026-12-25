//! Reads a list of wall jacks (switch, port, room, jack) and finds the ports
//! it speaks of. No database here. Developer notes:
//! `v2/docs/dev/wall-jacks.md`; user-facing: `v2/help/wall-jacks.md`.

use std::collections::HashMap;

use sentinel_store::jacks::Port;

/// Most lines of a list.
pub const MOST: usize = 20_000;
/// Longest room or jack.
pub const LONGEST: usize = 100;

/// A line of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// Its line, from 1.
    pub line: usize,
    /// The switch, as written.
    pub switch: String,
    /// The port, as written.
    pub port: String,
    /// The room.
    pub room: String,
    /// What is written on the jack.
    pub jack: String,
}

/// By the words people use.
fn column(heading: &str) -> Option<usize> {
    let plain: String = heading
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    match plain.as_str() {
        "switch" | "switchname" | "host" | "hostname" | "device" | "devicename" => Some(0),
        "port" | "switchport" | "interface" | "portname" => Some(1),
        "room" | "roomnumber" | "location" | "office" | "area" => Some(2),
        "jack" | "walljack" | "outlet" | "walloutlet" | "drop" | "wallport" | "socket" | "faceplate" => {
            Some(3)
        }
        _ => None,
    }
}

/// Reads a list. Says what is wrong when nobody can tell its columns, or when
/// there is nothing in it or too much.
pub fn read(text: &str) -> Result<Vec<Row>, String> {
    let mut rows = crate::several::rows(text);
    let Some((_, first)) = rows.first() else {
        return Err("There is nothing in it.".to_owned());
    };
    let heads: Vec<Option<usize>> = first.iter().map(|c| column(c)).collect();
    let has = |c: usize| heads.contains(&Some(c));
    let columns = if has(0) && has(1) && (has(2) || has(3)) {
        rows.remove(0);
        heads
    } else if first.len() == 4 && !(has(0) || has(1)) {
        vec![Some(0), Some(1), Some(2), Some(3)]
    } else {
        return Err("The first line has to name the columns: switch, port, room, jack.".to_owned());
    };
    if rows.is_empty() {
        return Err("There is nothing below the names of the columns.".to_owned());
    }
    if rows.len() > MOST {
        return Err(format!("These are more than {MOST} lines. Import them in parts."));
    }
    Ok(rows
        .into_iter()
        .map(|(line, row)| {
            let cell = |c: usize| {
                let mut of = columns.iter().zip(&row).filter(|(k, _)| **k == Some(c));
                of.next().map(|(_, v)| v.clone()).unwrap_or_default()
            };
            Row {
                line,
                switch: cell(0),
                port: cell(1),
                room: cell(2),
                jack: cell(3),
            }
        })
        .collect())
}

/// What is wrong with a room or a jack.
pub fn wrong(text: &str) -> Option<String> {
    if text.chars().count() > LONGEST {
        Some(format!("At most {LONGEST} characters for a room or a jack."))
    } else if text.chars().any(char::is_control) {
        Some("A room or a jack has to be on one line.".to_owned())
    } else {
        None
    }
}

/// `Gi1/0/9` as `gi` and `1/0/9`.
fn halves(name: &str) -> (String, String) {
    let name: String = name
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let at = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let (word, number) = name.split_at(at);
    (
        word.trim_end_matches(['-', '_', '.', ':', '#']).to_owned(),
        number.to_owned(),
    )
}

/// The ports of one switch, by what people call them.
#[derive(Debug, Default)]
pub struct Ports {
    /// Exactly as the switch says.
    exact: HashMap<String, Vec<usize>>,
    /// By the part with the numbers.
    numbers: HashMap<String, Vec<(String, usize)>>,
    /// By the last number.
    last: HashMap<String, Vec<usize>>,
    all: Vec<Port>,
}

impl Ports {
    /// Takes one more.
    pub fn push(&mut self, port: Port) {
        let n = self.all.len();
        for name in [&port.name, &port.long_name] {
            if name.is_empty() {
                continue;
            }
            let at = self.exact.entry(name.to_lowercase()).or_default();
            if at.last() != Some(&n) {
                at.push(n);
            }
            let (word, number) = halves(name);
            self.numbers.entry(number).or_default().push((word, n));
        }
        let (_, number) = halves(&port.name);
        if let Some(last) = number.rsplit(['/', ':']).next().filter(|l| !l.is_empty()) {
            self.last.entry(last.to_owned()).or_default().push(n);
        }
        self.all.push(port);
    }

    /// The port that somebody means: by its name, by a shorter form of it
    /// (`Gi1/0/9`, `1/0/9`), or by its number alone when only one port has it.
    pub fn find(&self, text: &str) -> Result<&Port, String> {
        let one = |mut all: Vec<usize>| {
            all.sort_unstable();
            all.dedup();
            match all.as_slice() {
                [] => None,
                [n] => Some(self.all.get(*n).ok_or_else(String::new)),
                _ => Some(Err(format!("More than one port could be {text}."))),
            }
        };
        let (word, number) = halves(text);
        let nameless = matches!(word.as_str(), "" | "port" | "p");
        let short = || {
            let all = self.numbers.get(&number).map(Vec::as_slice).unwrap_or_default();
            // `gi` is short for `gigabitethernet`, `te` is not.
            let fits = |w: &str| {
                nameless || (word.len() > 1 && !w.is_empty() && (w.starts_with(&word) || word.starts_with(w)))
            };
            all.iter()
                .filter(|(w, _)| !number.is_empty() && fits(w))
                .map(|(_, n)| *n)
                .collect()
        };
        let by_last = || {
            let digits = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
            let number = number.trim_start_matches('0');
            let all = self.last.get(number).filter(|_| nameless && digits);
            all.cloned().unwrap_or_default()
        };
        let exact = self.exact.get(&text.trim().to_lowercase());
        one(exact.cloned().unwrap_or_default())
            .or_else(|| one(short()))
            .or_else(|| one(by_last()))
            .unwrap_or_else(|| Err(format!("This switch has no port {text}.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(all: &[(&str, &str)]) -> Ports {
        let mut out = Ports::default();
        for (id, (name, long)) in (1..).zip(all) {
            out.push(Port {
                id,
                host_id: 1,
                name: (*name).to_owned(),
                long_name: (*long).to_owned(),
            });
        }
        out
    }

    fn found(p: &Ports, text: &str) -> String {
        match p.find(text) {
            Ok(p) => p.name.clone(),
            Err(why) => why,
        }
    }

    #[test]
    fn a_port_by_what_people_call_it() {
        let cisco = ports(&[
            ("Gi1/0/9", "GigabitEthernet1/0/9"),
            ("Te1/0/9", "TenGigabitEthernet1/0/9"),
            ("Gi2/0/9", "GigabitEthernet2/0/9"),
            ("Gi1/0/12", "GigabitEthernet1/0/12"),
        ]);
        for text in ["Gi1/0/9", "gigabitethernet1/0/9", "Gig 1/0/9", "gi 1/0/9"] {
            assert_eq!(found(&cisco, text), "Gi1/0/9", "{text}");
        }
        assert_eq!(found(&cisco, "Te1/0/9"), "Te1/0/9");
        assert_eq!(found(&cisco, "1/0/12"), "Gi1/0/12");
        assert_eq!(found(&cisco, "Port 12"), "Gi1/0/12");
        assert_eq!(found(&cisco, "1/0/9"), "More than one port could be 1/0/9.");
        assert_eq!(found(&cisco, "9"), "More than one port could be 9.");
        assert_eq!(found(&cisco, "Fa1/0/9"), "This switch has no port Fa1/0/9.");
        assert_eq!(found(&cisco, "Gi1/0/48"), "This switch has no port Gi1/0/48.");
        assert_eq!(found(&cisco, ""), "This switch has no port .");

        let edge = ports(&[("0/1", "Slot: 0 Port: 1 Gigabit"), ("0/11", ""), ("port3", "")]);
        assert_eq!(found(&edge, "0/1"), "0/1");
        assert_eq!(found(&edge, "01"), "0/1");
        assert_eq!(found(&edge, "11"), "0/11");
        assert_eq!(found(&edge, "port-3"), "port3");
        assert_eq!(found(&edge, "0/3"), "This switch has no port 0/3.");
    }

    #[test]
    fn columns_by_their_names() {
        let all = read("Wall jack;Switch;Panel;Port;Room #\n2B-17;annex-acc-01;A;0/9;\"214; east\"\n\n;annex-acc-01;A;0/10;")
            .expect("a list");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].line, 2);
        assert_eq!(
            [&all[0].switch, &all[0].port, &all[0].room, &all[0].jack],
            ["annex-acc-01", "0/9", "214; east", "2B-17"]
        );
        assert_eq!(all[1].line, 4);
    }

    #[test]
    fn four_columns_need_no_names() {
        let all = read("# HQ\ncore-sw-01\t0/9\t118\t1A-02").expect("a list");
        assert_eq!(all[0].room, "118");
        assert_eq!(all[0].jack, "1A-02");
    }

    #[test]
    fn lists_that_nobody_can_read() {
        assert!(read(" \n").is_err());
        assert!(read("switch,port,room,jack\n").is_err());
        assert!(
            read("core-sw-01,0/9,1A-02")
                .expect_err("no list")
                .starts_with("The first line")
        );
        assert!(
            read("switch,room,jack\na,b,c")
                .expect_err("no list")
                .starts_with("The first line")
        );
    }

    #[test]
    fn rooms_and_jacks() {
        assert_eq!(wrong("Room 214"), None);
        assert!(wrong(&"x".repeat(101)).is_some());
        assert!(wrong("a\nb").is_some());
    }
}
