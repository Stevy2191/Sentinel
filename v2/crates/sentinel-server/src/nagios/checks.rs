//! What a Nagios check becomes in Sentinel. Pure: a command line in, a
//! service's settings out, or the reason there is none.

use std::net::{IpAddr, SocketAddr};

use sentinel_nagios::{Host, Macros, Opt, Parsed, Shell, expand, options, split};
use serde_json::{Map, Value, json};

use crate::probes;
use crate::scheduler::ProbeKind;
use crate::services::{SecretChanges, ServiceKind};

/// What becomes of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Becomes {
    /// A check of Sentinel's own.
    Check(Check),
    /// Nagios checks nothing here.
    Nothing,
    /// Sentinel cannot do it yet.
    Later(Waits),
    /// It cannot be read, or asks for something Sentinel's check cannot do.
    No(String),
}

/// A check Sentinel does itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Kind.
    pub kind: ServiceKind,
    /// Settings.
    pub params: Value,
    /// Secrets, for a website that wants a password.
    pub secrets: SecretChanges,
    /// What differs from what Nagios did.
    pub notes: Vec<String>,
}

/// What a check waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Waits {
    /// SNMP.
    Snmp,
    /// The agent on servers, which also runs plugins.
    Agent,
    /// It only waits for results others send.
    Passive,
}

/// Everything about the host a command line can name.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    /// The host.
    pub host: &'a Host,
    /// The service's own macros and name.
    pub service: Option<&'a sentinel_nagios::Service>,
    /// Command lines by name.
    pub commands: &'a std::collections::BTreeMap<String, String>,
    /// `$USER1$` and so on.
    pub users: &'a Macros,
}

const fn opt(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        value: Some(true),
    }
}
const fn flag(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        value: None,
    }
}
const fn maybe(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        value: Some(false),
    }
}

const PING: &[Opt] = &[
    opt('H', "hostname"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('p', "packets"),
    opt('n', ""),
    opt('t', "timeout"),
    opt('i', ""),
    opt('I', ""),
    opt('b', ""),
    opt('T', ""),
    opt('m', ""),
    opt('l', ""),
    opt('s', ""),
    opt('L', "link"),
    flag('4', "use-ipv4"),
    flag('6', "use-ipv6"),
    flag('v', "verbose"),
];

const TCP: &[Opt] = &[
    opt('H', "hostname"),
    opt('p', "port"),
    opt('s', "send"),
    opt('e', "expect"),
    opt('q', "quit"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('t', "timeout"),
    opt('r', "refuse"),
    opt('M', "mismatch"),
    opt('m', "maxbytes"),
    opt('d', "delay"),
    opt('D', "certificate"),
    opt('r', "remote-version"),
    opt('f', "from"),
    opt('C', "command"),
    opt('R', "response"),
    opt('F', "fqdn"),
    opt('A', "authtype"),
    opt('U', "authuser"),
    opt('P', "authpass"),
    flag('S', "ssl"),
    flag('E', "escape"),
    flag('A', "all"),
    flag('j', "jail"),
    flag('4', "use-ipv4"),
    flag('6', "use-ipv6"),
    flag('v', "verbose"),
];

const HTTP: &[Opt] = &[
    opt('H', "hostname"),
    opt('I', "IP-address"),
    opt('p', "port"),
    opt('u', "url"),
    maybe('S', "ssl"),
    flag('\0', "sni"),
    opt('C', "certificate"),
    opt('J', "client-cert"),
    opt('K', "private-key"),
    opt('e', "expect"),
    opt('s', "string"),
    opt('d', "header-string"),
    opt('r', "regex"),
    opt('R', "eregi"),
    flag('l', "linespan"),
    flag('\0', "invert-regex"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('t', "timeout"),
    opt('a', "authorization"),
    opt('b', "proxy-authorization"),
    opt('f', "onredirect"),
    opt('m', "pagesize"),
    opt('M', "max-age"),
    opt('A', "useragent"),
    opt('k', "header"),
    opt('P', "post"),
    opt('j', "method"),
    opt('T', "content-type"),
    flag('N', "no-body"),
    flag('E', "extended-perfdata"),
    flag('B', "show-body"),
    flag('L', "link"),
    flag('D', "verify-cert"),
    flag('4', "use-ipv4"),
    flag('6', "use-ipv6"),
    flag('v', "verbose"),
];

const DNS: &[Opt] = &[
    opt('H', "hostname"),
    opt('s', "server"),
    opt('a', "expected-address"),
    opt('q', "querytype"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('t', "timeout"),
    flag('A', "expect-authority"),
    flag('n', "accept-cname"),
    flag('L', "all"),
    flag('v', "verbose"),
];

const DIG: &[Opt] = &[
    opt('H', "hostname"),
    opt('p', "port"),
    opt('l', "query_address"),
    opt('T', "record_type"),
    opt('a', "expected_address"),
    opt('A', "dig-arguments"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('t', "timeout"),
    flag('4', "use-ipv4"),
    flag('6', "use-ipv6"),
    flag('v', "verbose"),
];

const CERT: &[Opt] = &[
    opt('H', "host"),
    opt('p', "port"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('n', "cn"),
    opt('C', ""),
    opt('r', "rootcert"),
    opt('P', "protocol"),
    opt('t', "timeout"),
    opt('i', "issuer"),
    opt('L', "check-ssl-labs"),
    flag('N', "host-cn"),
    flag('A', "noauth"),
    flag('s', "selfsigned"),
    flag('a', "altnames"),
    flag('\0', "altnames"),
    flag('\0', "sni"),
    flag('\0', "ignore-ocsp"),
    flag('\0', "ignore-sct"),
    flag('v', "verbose"),
];

const DOMAIN: &[Opt] = &[
    opt('d', "domain"),
    opt('H', "hostname"),
    opt('w', "warning"),
    opt('c', "critical"),
    opt('P', "path"),
    opt('s', "server"),
    opt('t', "timeout"),
    opt('a', "cache-age"),
    opt('C', "cache-dir"),
    flag('v', "verbose"),
];

/// Reads a `check_command`.
pub fn check(command: &str, t: Target<'_>) -> Becomes {
    let (name, args) = split(command);
    if name.is_empty() {
        return Becomes::Nothing;
    }
    let Some(line) = t.commands.get(&name) else {
        return Becomes::No(format!("The command {name} is in none of the files."));
    };
    let mut macros = t.host.macros();
    macros.extend(t.users.iter().map(|(k, v)| (k.clone(), v.clone())));
    if let Some(s) = t.service {
        macros.extend(s.custom.iter().map(|(k, v)| (k.clone(), v.clone())));
        macros.insert("SERVICEDESC".to_owned(), s.name.clone());
    }
    let Shell::Words(mut words) = Shell::read(&expand(line, &args, &macros)) else {
        return Becomes::Later(Waits::Agent);
    };
    // Through an interpreter, the script is what counts.
    while words.len() > 1
        && matches!(
            plugin(&words[0]),
            "perl" | "python" | "python3" | "sh" | "bash" | "sudo" | "env"
        )
    {
        words.remove(0);
    }
    if words.is_empty() {
        return Becomes::No(format!("The command {name} is empty."));
    }
    let program = words.remove(0);
    named(plugin(&program), &words, t.host)
}

/// `/usr/lib/nagios/plugins/check_ping.pl` is `check_ping`.
fn plugin(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    // `$USER1$/x` was already filled in, or not; either way it is before.
    [".pl", ".py", ".sh", ".exe", ".php", ".rb"]
        .iter()
        .find_map(|e| name.strip_suffix(e))
        .unwrap_or(name)
}

fn named(plugin: &str, words: &[String], host: &Host) -> Becomes {
    let result = match plugin {
        "check_ping" | "check_icmp" | "check_fping" | "check_host" => ping(plugin, words, host),
        "check_tcp" => tcp(words, host, None),
        "check_ssh" => tcp(words, host, Some((22, false, "SSH-"))),
        "check_ftp" => tcp(words, host, Some((21, false, "220"))),
        "check_smtp" => tcp(words, host, Some((25, false, "220"))),
        "check_ssmtp" => tcp(words, host, Some((465, true, "220"))),
        "check_pop" => tcp(words, host, Some((110, false, "+OK"))),
        "check_spop" => tcp(words, host, Some((995, true, "+OK"))),
        "check_imap" => tcp(words, host, Some((143, false, "* OK"))),
        "check_simap" => tcp(words, host, Some((993, true, "* OK"))),
        "check_nntp" => tcp(words, host, Some((119, false, "20"))),
        "check_http" | "check_https" | "check_curl" => website(words, host),
        "check_dns" => dns(words, host),
        "check_dig" => dig(words, host),
        "check_ssl_cert" | "check_ssl_certificate" | "check_cert" => certificate(words, host),
        "check_domain" | "check_whois" | "check_expiration" => domain(words, host),
        "check_dummy" => return Becomes::Nothing,
        "check_udp" | "check_dhcp" | "check_ntp" | "check_ntp_time" | "check_ntp_peer" | "check_rpc" => {
            Err("Sentinel has no such check.".to_owned())
        }
        p if SNMP.iter().any(|s| p.contains(s)) => return Becomes::Later(Waits::Snmp),
        _ => return Becomes::Later(Waits::Agent),
    };
    match result {
        Ok(check) => match problem(&check) {
            None => Becomes::Check(check),
            Some(why) => Becomes::No(why),
        },
        Err(why) => Becomes::No(why),
    }
}

/// In the names of plugins that ask with SNMP.
const SNMP: [&str; 18] = [
    "snmp",
    "ifstatus",
    "ifoperstatus",
    "mrtg",
    "interface",
    "nwc_health",
    "cisco",
    "traffic",
    "bandwidth",
    "hpjd",
    "printer",
    "apc",
    "tripplite",
    "eaton",
    "fortigate",
    "ubnt",
    "unifi",
    "catalyst",
];

/// Whether Sentinel's own check would refuse the settings.
fn problem(c: &Check) -> Option<String> {
    let kind = match c.kind {
        ServiceKind::Icmp => ProbeKind::Icmp,
        ServiceKind::Tcp => ProbeKind::Tcp,
        ServiceKind::Http => ProbeKind::Http,
        ServiceKind::Tls => ProbeKind::Tls,
        ServiceKind::Dns => ProbeKind::Dns,
        ServiceKind::Domain => ProbeKind::Domain,
        _ => return None,
    };
    let errors = probes::check_params(kind, &c.params).err()?;
    errors
        .into_iter()
        .next()
        .map(|(field, why)| format!("Its setting {field} does not fit: {why}"))
}

type Answer = Result<Check, String>;

fn read(words: &[String], known: &[Opt]) -> Result<Parsed, String> {
    if words.iter().any(|w| has_macro(w)) {
        return Err(
            "It uses a macro that is in none of the files. If it starts with $USER, add resource.cfg."
                .to_owned(),
        );
    }
    options(words, known).map_err(|o| format!("Its option {o} is not one Sentinel knows."))
}

/// A macro nobody filled in.
fn has_macro(word: &str) -> bool {
    word.split_once('$')
        .and_then(|(_, r)| r.split_once('$'))
        .is_some_and(|(n, _)| {
            !n.is_empty()
                && n.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Whether a name on the command line is this host.
fn is_host(name: &str, host: &Host) -> bool {
    let same = |a: &str| {
        a.trim_end_matches('.')
            .eq_ignore_ascii_case(name.trim_end_matches('.'))
    };
    same(&host.address) || same(&host.name)
}

fn own(name: Option<&str>, host: &Host) -> Result<(), String> {
    match name {
        Some(n) if !is_host(n, host) => Err(format!(
            "It checks {n}, not this host. Add that as a host of its own."
        )),
        _ => Ok(()),
    }
}

fn check_of(kind: ServiceKind, params: Map<String, Value>, notes: Vec<String>) -> Check {
    Check {
        kind,
        params: Value::Object(params),
        secrets: SecretChanges::new(),
        notes,
    }
}

/// The upper end of a threshold: `5`, `0:5`, `:5`. Others (`@`, `5:`) mean
/// something else.
fn upper(range: &str) -> Option<f64> {
    let range = range.trim();
    let end = match range.split_once(':') {
        Some(("" | "0" | "~", end)) => end,
        Some(_) => return None,
        None => range,
    };
    end.parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

/// Whole and within limits.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn whole(n: f64, min: u64, max: u64) -> u64 {
    (n.round().max(0.0) as u64).clamp(min, max)
}

/// Thresholds in seconds, as milliseconds.
fn times(p: &Parsed, max: u64, params: &mut Map<String, Value>, notes: &mut Vec<String>) {
    let ms = |name: &str| p.get(name).map(|v| upper(v).map(|s| whole(s * 1000.0, 1, max)));
    match (ms("w"), ms("c")) {
        (Some(None), _) | (_, Some(None)) => {
            notes.push("Its limits for the time are not carried over.".to_owned());
        }
        (w, c) => {
            let (w, c) = (w.flatten(), c.flatten());
            // Nagios looks at the critical limit first.
            let w = w.map(|w| c.map_or(w, |c| w.min(c)));
            if let Some(w) = w {
                params.insert("warn_ms".to_owned(), json!(w));
            }
            if let Some(c) = c {
                params.insert("crit_ms".to_owned(), json!(c));
            }
        }
    }
}

fn ping(plugin: &str, words: &[String], host: &Host) -> Answer {
    let p = read(words, PING)?;
    // The old way: check_ping host 100,20% 500,60%
    let mut rest = p.rest.iter();
    let name = p.get("H").or_else(|| rest.next().map(String::as_str));
    if let Some(n) = name {
        own(Some(n), host)?;
    }
    let mut params = Map::new();
    let mut notes = Vec::new();
    let warn = p.get("w").or_else(|| rest.next().map(String::as_str));
    let crit = p.get("c").or_else(|| rest.next().map(String::as_str));
    let mut limits = [None, None];
    for (at, given) in [warn, crit].into_iter().enumerate() {
        let Some(given) = given else { continue };
        let mut parts = given.split(',');
        let rtt = parts
            .next()
            .and_then(|v| v.trim().trim_end_matches("ms").parse::<f64>().ok());
        let loss = parts
            .next()
            .and_then(|v| v.trim().trim_end_matches('%').parse::<f64>().ok());
        match (rtt, loss) {
            (Some(r), Some(l)) => limits[at] = Some((whole(r, 1, 60_000), whole(l, 0, 100))),
            _ => notes.push(format!("Its limit {given} is not carried over.")),
        }
    }
    if let [w, Some((crtt, closs))] = limits {
        let (wrtt, wloss) = w.unwrap_or((crtt, closs));
        params.insert("warn_rtt_ms".to_owned(), json!(wrtt.min(crtt)));
        params.insert("crit_rtt_ms".to_owned(), json!(crtt));
        params.insert("warn_loss_pct".to_owned(), json!(wloss.min(closs)));
        params.insert("crit_loss_pct".to_owned(), json!(closs));
    } else if let [Some((wrtt, wloss)), None] = limits {
        params.insert("warn_rtt_ms".to_owned(), json!(wrtt.min(500)));
        params.insert("warn_loss_pct".to_owned(), json!(wloss.min(60)));
    }
    let count = if plugin == "check_ping" {
        p.get("p")
    } else {
        p.get("n")
    };
    if let Some(n) = count.and_then(|n| n.parse::<u64>().ok()) {
        params.insert("count".to_owned(), json!(n.clamp(1, 20)));
    }
    Ok(check_of(ServiceKind::Icmp, params, notes))
}

/// `(port, TLS, what the server says first)` of the plugins that are
/// `check_tcp` with other defaults.
fn tcp(words: &[String], host: &Host, plugin: Option<(u16, bool, &str)>) -> Answer {
    let p = read(words, TCP)?;
    own(p.get("H").or_else(|| p.rest.first().map(String::as_str)), host)?;
    let mut params = Map::new();
    let mut notes = Vec::new();
    let port: u16 = match (p.get("p"), plugin) {
        (Some(port), _) => port.parse().map_err(|_| format!("{port} is not a port."))?,
        (None, Some((port, ..))) => port,
        (None, None) => return Err("It has no port.".to_owned()),
    };
    params.insert("port".to_owned(), json!(port));
    // check_smtp's -S means STARTTLS, which is something else.
    let tls = match plugin {
        None => p.has("S"),
        Some((_, tls, _)) => {
            if p.has("S") && !tls {
                notes.push("It does not check the encrypted part after STARTTLS.".to_owned());
            }
            tls
        }
    };
    if let Some(days) = p.get("D").filter(|_| plugin.is_none_or(|(port, ..)| port != 25)) {
        let mut c = days_left(days, port)?;
        c.notes = notes;
        return Ok(c);
    }
    if tls {
        params.insert("tls".to_owned(), json!(true));
        // The plugin does not look at who made the certificate.
        params.insert("tls_verify".to_owned(), json!(false));
    }
    let escapes = p.has("E");
    let text = |t: &str| {
        // Sentinel always reads \n and the like; Nagios only with -E.
        if escapes {
            t.to_owned()
        } else {
            t.replace('\\', "\\\\")
        }
    };
    if let Some(s) = p.get("s") {
        params.insert("send".to_owned(), json!(text(s)));
    }
    let mut expected = p.all("e");
    match (expected.next(), plugin) {
        (Some(e), _) => {
            params.insert("expect".to_owned(), json!(text(e)));
            if expected.next().is_some() {
                notes.push("Only the first of the texts it waits for is carried over.".to_owned());
            }
        }
        (None, Some((_, _, says))) => {
            params.insert("expect".to_owned(), json!(says));
        }
        (None, None) => {}
    }
    if ["U", "C", "R"].iter().any(|o| p.has(o)) {
        notes.push("It checks that the server answers, not the rest of what the plugin tried.".to_owned());
    }
    if p.has("r") && plugin.is_none() {
        notes.push("What it does when the port is closed is not carried over.".to_owned());
    }
    times(&p, 60_000, &mut params, &mut notes);
    Ok(check_of(ServiceKind::Tcp, params, notes))
}

/// `-C 30,14` or `-C 30`: a certificate's days.
fn days_left(days: &str, port: u16) -> Answer {
    let mut parts = days.split(',').map(|d| d.trim().parse::<u64>());
    let (Some(Ok(warn)), crit) = (parts.next(), parts.next()) else {
        return Err(format!("{days} is not a number of days."));
    };
    let crit = crit.and_then(Result::ok).unwrap_or(0);
    let mut params = Map::new();
    params.insert("port".to_owned(), json!(port));
    params.insert("warn_days".to_owned(), json!(warn.max(crit).clamp(1, 365)));
    params.insert("crit_days".to_owned(), json!(crit.min(365)));
    // These plugins only look at the date.
    params.insert("check_chain".to_owned(), json!(false));
    Ok(check_of(ServiceKind::Tls, params, Vec::new()))
}

fn website(words: &[String], host: &Host) -> Answer {
    let p = read(words, HTTP)?;
    let mut notes = Vec::new();
    let name = p.get("H").or_else(|| p.rest.first().map(String::as_str));
    // -I is where it connects, -H the name it asks for.
    let (name, at) = match (name, p.get("I")) {
        (Some(n), at) => (n, at),
        (None, Some(at)) => (at, None),
        (None, None) => (host.address.as_str(), None),
    };
    let (name, name_port) = match name.rsplit_once(':') {
        Some((n, port)) if !n.contains(':') && port.parse::<u16>().is_ok() => (n, Some(port)),
        _ => (name, None),
    };
    let tls = p.has("S") || p.has("C") || p.has("sni") && p.get("p") == Some("443");
    let port: u16 = match p.get("p").or(name_port) {
        Some(port) => port.parse().map_err(|_| format!("{port} is not a port."))?,
        None => {
            if tls {
                443
            } else {
                80
            }
        }
    };
    if let Some(days) = p.get("C") {
        own(Some(at.unwrap_or(name)), host)?;
        let mut c = days_left(days, port)?;
        if name.parse::<IpAddr>().is_err()
            && let Some(params) = c.params.as_object_mut()
        {
            params.insert("server_name".to_owned(), json!(name));
        }
        return Ok(c);
    }

    let mut params = Map::new();
    let path = p.get("u").unwrap_or("/");
    let url = if path.starts_with("http://") || path.starts_with("https://") {
        path.to_owned()
    } else {
        let shown = if name.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{name}]")
        } else {
            name.to_owned()
        };
        let scheme = if tls { "https" } else { "http" };
        let port = match (tls, port) {
            (true, 443) | (false, 80) => String::new(),
            (_, port) => format!(":{port}"),
        };
        format!("{scheme}://{shown}{port}/{}", path.trim_start_matches('/'))
    };
    if let Some(at) = at
        && !at.eq_ignore_ascii_case(name)
    {
        notes.push(format!("It opens {name} where DNS says it is, not at {at}."));
    }
    if url.starts_with("https:") && !p.has("D") {
        // The plugin does not look at who made the certificate.
        params.insert("tls_verify".to_owned(), json!(false));
    }
    params.insert("url".to_owned(), json!(url));

    match p
        .get("j")
        .or_else(|| p.has("P").then_some("POST"))
        .or_else(|| p.has("N").then_some("HEAD"))
    {
        Some(m) if !m.eq_ignore_ascii_case("GET") => {
            params.insert("method".to_owned(), json!(m.to_ascii_uppercase()));
        }
        _ => {}
    }
    if let Some(body) = p.get("P") {
        params.insert("body".to_owned(), json!(body));
    }
    // "ok", which is what the plugin does by itself, takes a redirect as
    // fine without following it.
    let follows = matches!(p.get("f"), Some("follow" | "sticky" | "stickyport" | "curl"));
    params.insert("follow_redirects".to_owned(), json!(follows));
    let codes: Option<String> = p.get("e").map(|e| {
        e.split(',')
            .filter_map(|c| {
                c.split_whitespace()
                    .find(|w| w.len() == 3 && w.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect::<Vec<_>>()
            .join(",")
    });
    match (codes, p.get("f")) {
        (Some(c), _) if !c.is_empty() => {
            params.insert("status_codes".to_owned(), json!(c));
        }
        (Some(_), _) => notes.push("The first line it waits for is not carried over.".to_owned()),
        (None, Some("warning" | "critical")) => {
            params.insert("status_codes".to_owned(), json!("200-299"));
        }
        (None, _) => {}
    }
    match (p.get("s"), p.get("r").or_else(|| p.get("R"))) {
        (Some(s), _) => {
            params.insert("keyword".to_owned(), json!(s));
        }
        (None, Some(r))
            if !r.contains([
                '\\', '^', '$', '.', '|', '?', '*', '+', '(', ')', '[', ']', '{', '}',
            ]) =>
        {
            let key = if p.has("invert-regex") {
                "keyword_absent"
            } else {
                "keyword"
            };
            params.insert(key.to_owned(), json!(r));
        }
        (None, Some(_)) => {
            notes.push(
                "The pattern it looks for is not carried over; add a word the page must have.".to_owned(),
            );
        }
        (None, None) => {}
    }
    let mut headers = Map::new();
    for h in p.all("k") {
        if let Some((k, v)) = h.split_once(':') {
            if probes::secret_header(k.trim()) {
                return Err(
                    "It sends a secret in a header. Add it by hand, with the sign-in of the check."
                        .to_owned(),
                );
            }
            headers.insert(k.trim().to_owned(), json!(v.trim()));
        }
    }
    for (o, name) in [("A", "User-Agent"), ("T", "Content-Type")] {
        if let Some(v) = p.get(o) {
            headers.insert(name.to_owned(), json!(v));
        }
    }
    if !headers.is_empty() {
        params.insert("headers".to_owned(), Value::Object(headers));
    }
    if p.has("m") || p.has("M") || p.has("d") {
        notes.push("What it asks of the size, age or headers of the page is not carried over.".to_owned());
    }
    if p.has("J") {
        return Err("It shows a client certificate. Add it by hand, with the certificate.".to_owned());
    }
    if p.has("b") {
        return Err("It goes through a proxy.".to_owned());
    }
    times(&p, 120_000, &mut params, &mut notes);
    let mut secrets = SecretChanges::new();
    if let Some((user, password)) = p.get("a").and_then(|a| a.split_once(':')) {
        if !url.starts_with("https:") {
            return Err(
                "It sends a password without encryption; Sentinel does that only over HTTPS.".to_owned(),
            );
        }
        params.insert("auth".to_owned(), json!("basic"));
        params.insert("username".to_owned(), json!(user));
        secrets.insert("password".to_owned(), Some(password.to_owned()));
    }
    let mut c = check_of(ServiceKind::Http, params, notes);
    c.secrets = secrets;
    Ok(c)
}

/// A DNS server as Sentinel wants it: an address. `None` for a name.
fn server(name: &str, port: Option<&str>) -> Option<String> {
    let ip: IpAddr = name.parse().ok()?;
    match port.and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != 53) {
        Some(port) => Some(SocketAddr::new(ip, port).to_string()),
        None => Some(ip.to_string()),
    }
}

fn dns(words: &[String], host: &Host) -> Answer {
    let p = read(words, DNS)?;
    let mut params = Map::new();
    let mut notes = Vec::new();
    let name = p
        .get("H")
        .or_else(|| p.rest.first().map(String::as_str))
        .ok_or_else(|| "It has no name to look up.".to_owned())?;
    params.insert("name".to_owned(), json!(name));
    let reverse = name.parse::<IpAddr>().is_ok();
    let kind = p
        .get("q")
        .map_or(if reverse { "PTR" } else { "A" }, |q| q.trim_start_matches('-'));
    let kind = kind.strip_prefix("querytype=").unwrap_or(kind);
    params.insert("type".to_owned(), json!(kind.to_ascii_uppercase()));
    if let Some(s) = p.get("s").or_else(|| p.rest.get(1).map(String::as_str)) {
        match server(s, None).or_else(|| is_host(s, host).then(|| server(&host.address, None)).flatten()) {
            Some(s) => {
                params.insert("server".to_owned(), json!(s));
            }
            None => return Err(format!("It asks the server {s}; Sentinel needs its IP address.")),
        }
    }
    let expected: Vec<&str> = p
        .all("a")
        .flat_map(|a| a.split(','))
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect();
    if expected.iter().any(|e| e.contains('/')) {
        notes.push("The network it expects the answer in is not carried over.".to_owned());
    } else if !expected.is_empty() {
        params.insert("expect".to_owned(), json!(expected));
        // Unless told to want all, the plugin takes any of them.
        if expected.len() > 1 && !p.has("L") {
            notes.push("All of the answers it expects must be there, not just one.".to_owned());
        }
    }
    times(&p, 60_000, &mut params, &mut notes);
    Ok(check_of(ServiceKind::Dns, params, notes))
}

fn dig(words: &[String], host: &Host) -> Answer {
    let p = read(words, DIG)?;
    let mut params = Map::new();
    let mut notes = Vec::new();
    let name = p
        .get("l")
        .ok_or_else(|| "It has no name to look up.".to_owned())?;
    params.insert("name".to_owned(), json!(name));
    params.insert(
        "type".to_owned(),
        json!(p.get("T").unwrap_or("A").to_ascii_uppercase()),
    );
    let asked = p.get("H").unwrap_or(&host.address);
    let asked = if is_host(asked, host) {
        &host.address
    } else {
        asked
    };
    match server(asked, p.get("p")) {
        Some(s) => {
            params.insert("server".to_owned(), json!(s));
        }
        None => {
            return Err(format!(
                "It asks the server {asked}; Sentinel needs its IP address."
            ));
        }
    }
    if let Some(a) = p.get("a") {
        params.insert("expect".to_owned(), json!([a]));
    }
    if p.has("A") {
        notes.push("Its extra options for dig are not carried over.".to_owned());
    }
    times(&p, 60_000, &mut params, &mut notes);
    Ok(check_of(ServiceKind::Dns, params, notes))
}

fn days(p: &Parsed, params: &mut Map<String, Value>, notes: &mut Vec<String>) {
    let read = |o: &str| p.get(o).map(|v| v.trim_end_matches(':').parse::<u64>().ok());
    match (read("w"), read("c")) {
        (Some(None), _) | (_, Some(None)) => {
            notes.push("Its limits for the days are not carried over.".to_owned());
        }
        (w, c) => {
            if let Some(c) = c.flatten() {
                params.insert("crit_days".to_owned(), json!(c.min(365)));
                let w = w.flatten().unwrap_or(c).max(c);
                params.insert("warn_days".to_owned(), json!(w.clamp(1, 365)));
            } else if let Some(w) = w.flatten() {
                params.insert("warn_days".to_owned(), json!(w.clamp(1, 365)));
                params.insert("crit_days".to_owned(), json!(w.min(7)));
            }
        }
    }
}

fn certificate(words: &[String], host: &Host) -> Answer {
    let p = read(words, CERT)?;
    let mut params = Map::new();
    let mut notes = Vec::new();
    let asked = p.get("H").or_else(|| p.rest.first().map(String::as_str));
    let name = p.get("n").filter(|n| !n.is_empty() && !n.contains('*'));
    match asked {
        Some(a) if !is_host(a, host) => {
            // Another name for this host, or another host: only DNS knows.
            return Err(format!(
                "It checks the certificate of {a}, not of this host. Add that as a host of its own."
            ));
        }
        _ => {}
    }
    if let Some(n) = name {
        params.insert("server_name".to_owned(), json!(n));
    }
    if let Some(port) = p.get("p") {
        let port: u16 = port.parse().map_err(|_| format!("{port} is not a port."))?;
        params.insert("port".to_owned(), json!(port));
    }
    if let Some(protocol) = p.get("P").filter(|x| !matches!(*x, "https" | "http" | "h2")) {
        return Err(format!(
            "It reads the certificate through {protocol}, which Sentinel cannot."
        ));
    }
    if p.has("s") || p.has("A") || p.has("r") {
        params.insert("check_chain".to_owned(), json!(false));
    }
    days(&p, &mut params, &mut notes);
    Ok(check_of(ServiceKind::Tls, params, notes))
}

fn domain(words: &[String], host: &Host) -> Answer {
    let p = read(words, DOMAIN)?;
    let mut params = Map::new();
    let mut notes = Vec::new();
    let name = p
        .get("d")
        .or_else(|| p.get("H"))
        .or_else(|| p.rest.first().map(String::as_str))
        .unwrap_or(&host.address);
    params.insert("domain".to_owned(), json!(name.to_ascii_lowercase()));
    days(&p, &mut params, &mut notes);
    Ok(check_of(ServiceKind::Domain, params, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A command line on a host `web-01`, 10.20.1.5.
    fn run(line: &str) -> Becomes {
        with_args(line, "")
    }

    fn with_args(line: &str, args: &str) -> Becomes {
        let host = Host {
            name: "web-01".into(),
            address: "10.20.1.5".into(),
            ..Host::default()
        };
        let commands = BTreeMap::from([("c".to_owned(), line.to_owned())]);
        let users = Macros::from([("USER1".to_owned(), "/usr/lib/nagios/plugins".to_owned())]);
        let target = Target {
            host: &host,
            service: None,
            commands: &commands,
            users: &users,
        };
        check(&format!("c{args}"), target)
    }

    fn params(line: &str) -> (ServiceKind, Value) {
        match run(line) {
            Becomes::Check(c) => (c.kind, c.params),
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn pings() {
        let want = json!({"warn_rtt_ms": 100, "crit_rtt_ms": 500, "warn_loss_pct": 20, "crit_loss_pct": 60});
        let line = "$USER1$/check_ping -H $HOSTADDRESS$ -w $ARG1$ -c $ARG2$";
        let Becomes::Check(c) = with_args(line, "!100.0,20%!500.0,60%") else {
            panic!()
        };
        assert_eq!((c.kind, c.params), (ServiceKind::Icmp, want.clone()));
        let (_, icmp) = params("$USER1$/check_icmp -H 10.20.1.5 -w 100.0,20% -c 500.0,60% -n 50");
        assert_eq!(icmp["count"], 20);
        assert_eq!(params("/x/check_ping 10.20.1.5 100,20% 500,60%").1, want);
        // Another address is another host.
        assert!(matches!(
            run("/x/check_ping -H 10.20.9.9 -w 1,1% -c 2,2%"),
            Becomes::No(_)
        ));
    }

    #[test]
    fn ports() {
        assert_eq!(
            params("/x/check_tcp -H 10.20.1.5 -p 3306 -w 1 -c 2.5"),
            (
                ServiceKind::Tcp,
                json!({"port": 3306, "warn_ms": 1000, "crit_ms": 2500})
            )
        );
        assert_eq!(
            params("/x/check_ssh -p 2222 10.20.1.5"),
            (ServiceKind::Tcp, json!({"port": 2222, "expect": "SSH-"}))
        );
        assert_eq!(params("/x/check_simap -H web-01").1["tls"], true);
        assert_eq!(
            params("/x/check_tcp -H web-01 -p 636 -D 30,14").0,
            ServiceKind::Tls
        );
        assert!(matches!(run("/x/check_tcp -H web-01"), Becomes::No(_)));
    }

    #[test]
    fn websites() {
        assert_eq!(
            params("/x/check_http -H www.example.org -I $HOSTADDRESS$ -S -u /health -s OK -e 200 -f follow"),
            (
                ServiceKind::Http,
                json!({"url": "https://www.example.org/health", "tls_verify": false,
                       "follow_redirects": true, "status_codes": "200", "keyword": "OK"})
            )
        );
        assert_eq!(
            params("/x/check_http -I 10.20.1.5 -p 8080").1["url"],
            "http://10.20.1.5:8080/"
        );
        // Without -I it is another host's certificate.
        assert!(matches!(
            run("/x/check_http -H www.example.org --ssl -C 30"),
            Becomes::No(_)
        ));
        assert_eq!(
            params("/x/check_http -H www.example.org -I 10.20.1.5 --ssl -C 30,14"),
            (
                ServiceKind::Tls,
                json!({"port": 443, "warn_days": 30, "crit_days": 14, "check_chain": false,
                       "server_name": "www.example.org"})
            )
        );
    }

    #[test]
    fn passwords_need_https_and_stay_out_of_the_settings() {
        assert!(matches!(
            run("/x/check_http -H web-01 -a sam:hunter2"),
            Becomes::No(_)
        ));
        let Becomes::Check(c) = run("/x/check_http -H web-01 -S -a sam:hunter2") else {
            panic!()
        };
        assert_eq!(c.params["username"], "sam");
        assert!(!c.params.to_string().contains("hunter2"));
        assert_eq!(c.secrets["password"].as_deref(), Some("hunter2"));
        // Nor does a reason repeat what it was given.
        for line in [
            "/x/check_http -H web-01 -k 'Authorization: hunter2'",
            "/x/check_http --hunter2 x",
        ] {
            assert!(
                !format!("{:?}", run(line)).contains("Authorization: hunter2"),
                "{line}"
            );
        }
    }

    #[test]
    fn names() {
        assert_eq!(
            params("/x/check_dns -H www.example.org -s 10.20.1.5 -a 10.20.1.9"),
            (
                ServiceKind::Dns,
                json!({"name": "www.example.org", "type": "A", "server": "10.20.1.5", "expect": ["10.20.1.9"]})
            )
        );
        assert_eq!(
            params("/x/check_dig -H web-01 -l example.org -T MX").1,
            json!({"name": "example.org", "type": "MX", "server": "10.20.1.5"})
        );
        assert_eq!(
            params("/x/check_domain -d Example.org -w 30 -c 10"),
            (
                ServiceKind::Domain,
                json!({"domain": "example.org", "warn_days": 30, "crit_days": 10})
            )
        );
    }

    #[test]
    fn what_waits() {
        assert_eq!(run("/x/check_snmp -H web-01 -o x"), Becomes::Later(Waits::Snmp));
        assert_eq!(
            run("/x/check_nrpe -H web-01 -c load"),
            Becomes::Later(Waits::Agent)
        );
        assert_eq!(
            run("/x/check_ping -H web-01 | grep x"),
            Becomes::Later(Waits::Agent)
        );
        assert_eq!(run("/opt/own/check_thing"), Becomes::Later(Waits::Agent));
        assert_eq!(run("/x/check_dummy 0 fine"), Becomes::Nothing);
        assert!(matches!(
            run("/x/check_ping -H $_HOSTILO$ -w 1,1% -c 2,2%"),
            Becomes::No(_)
        ));
    }
}
