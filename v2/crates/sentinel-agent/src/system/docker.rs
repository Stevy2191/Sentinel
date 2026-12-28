//! Containers of Docker, when an administrator turned this on: whoever may
//! talk to Docker can become root, so nothing here runs before that.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sentinel_core::agent::catalog;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{Word, float, named};
use crate::sample::Point;

const SOCKET: &str = "/var/run/docker.sock";
/// The kernel says how much each uses, so Docker is asked less often.
const EVERY: Duration = Duration::from_secs(25);
/// Details that Docker does not list change with the state, or seldom.
const DETAILS_EVERY: Duration = Duration::from_secs(120);
/// Docker may hang, and the agent has more to do.
const PATIENCE: Duration = Duration::from_secs(2);
/// What went through all of them is asked no longer than this. An old Docker
/// (before 20.10) takes a second or two for each.
const TRAFFIC_WITHIN: Duration = Duration::from_secs(2);
/// More than this many is nothing for a person.
const MOST: usize = 100;
/// Of the ports of one.
const MOST_PORTS: usize = 20;
/// In 2013. No image is older.
const DOCKER_BEGAN: Duration = Duration::from_secs(1_356_998_400);
/// An answer longer than this is not read.
const LONGEST: u64 = 16 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    id: String,
    #[serde(default, rename = "ImageID")]
    image_id: String,
    #[serde(default)]
    names: Vec<String>,
    /// `running`, `exited`, `restarting` and so on.
    state: String,
    #[serde(default)]
    labels: Option<HashMap<String, String>>,
    #[serde(default)]
    ports: Option<Vec<Port>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Port {
    #[serde(rename = "IP")]
    ip: String,
    private_port: u16,
    /// Of the host; without one it is only for other containers.
    public_port: Option<u16>,
    r#type: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Details {
    state: State,
    restart_count: u32,
    host_config: HostConfig,
    config: Config,
    network_settings: NetworkSettings,
}

/// Never add its environment here: it often holds passwords.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Config {
    image: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct NetworkSettings {
    networks: Option<BTreeMap<String, Network>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Network {
    #[serde(rename = "IPAddress")]
    address: String,
}

/// What went through one since it started. Docker names these in small letters.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Stats {
    /// Not there when it uses the network of the host.
    networks: Option<HashMap<String, Traffic>>,
    blkio_stats: Blocks,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Traffic {
    rx_bytes: u64,
    tx_bytes: u64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Blocks {
    io_service_bytes_recursive: Option<Vec<Block>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Block {
    op: String,
    value: u64,
}

/// Bytes since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Through {
    /// In and out.
    network: Option<(u64, u64)>,
    /// Read and written; `None` when the kernel counted nothing, which it also
    /// says where it does not count at all.
    disk: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct State {
    exit_code: i64,
    #[serde(rename = "OOMKilled")]
    oom_killed: bool,
    started_at: String,
    health: Option<Health>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Health {
    status: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct HostConfig {
    restart_policy: RestartPolicy,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct RestartPolicy {
    name: String,
}

/// Never add its configuration here, for the same reason.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Image {
    created: String,
}

/// What was found the last time.
#[derive(Debug, Default)]
pub struct Docker {
    on: bool,
    asked: Option<Instant>,
    details: HashMap<String, (Instant, String, Details)>,
    /// When each image was made, by its identity. That never changes.
    images: HashMap<String, Option<SystemTime>>,
    /// Those that run, by name, with their identity.
    running: BTreeMap<String, String>,
    /// What had gone through each, by identity.
    through: HashMap<String, (Instant, Through)>,
    words: Vec<Word>,
    levels: Vec<Point>,
}

/// What Docker and the kernel say of all containers.
#[derive(Debug, Default)]
pub struct Containers {
    pub words: Vec<Word>,
    pub levels: Vec<Point>,
    /// Processor time of each since it started, in microseconds.
    pub cpu: BTreeMap<String, u64>,
}

impl Docker {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    /// The name of one that runs.
    pub fn name(&self, id: &str) -> Option<&str> {
        self.running
            .iter()
            .find(|(_, i)| *i == id)
            .map(|(name, _)| name.as_str())
    }

    pub fn hurry(&mut self) {
        self.asked = None;
    }

    pub fn read(&mut self, now: Instant) -> io::Result<Containers> {
        if !self.on {
            return Ok(Containers::default());
        }
        if self.asked.is_none_or(|at| now.duration_since(at) >= EVERY) {
            self.asked = Some(now);
            self.words.clear();
            self.levels.clear();
            self.running.clear();
            let mut ask = |path: &str| get(Path::new(SOCKET), path);
            self.ask(&mut ask, now)?;
            self.traffic(&mut ask);
        }
        let mut found = Containers {
            words: self.words.clone(),
            levels: self.levels.clone(),
            cpu: BTreeMap::new(),
        };
        for (name, id) in &self.running {
            let used = used(Path::new("/sys/fs/cgroup"), id);
            if let Some(cpu) = used.cpu {
                found.cpu.insert(name.clone(), cpu);
            }
            let memory = used.memory.map(float);
            found
                .levels
                .extend(memory.map(|m| Point::of(catalog::CONTAINER_MEMORY, name, m)));
        }
        Ok(found)
    }

    fn ask(&mut self, get: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>, now: Instant) -> io::Result<()> {
        let mut all: Vec<Listed> = parse(&get("/containers/json?all=1")?)?;
        all.retain(|c| !of_a_build(c));
        all.sort_by(|a, b| name(a).cmp(name(b)));
        self.details.retain(|id, _| all.iter().any(|c| c.id == *id));
        self.images.retain(|id, _| all.iter().any(|c| c.image_id == *id));
        let mut trouble = Vec::new();
        for container in all.iter().take(MOST) {
            let details = self.details(get, container, now)?;
            let name = name(container);
            let (state, bad) = state(&container.state, &details);
            if bad {
                trouble.push(format!("{name} ({state})"));
            }
            if container.state == "running" {
                self.running.insert(name.to_owned(), container.id.clone());
            }
            self.words.push(Word::of(catalog::CONTAINER_STATE, name, &state));
            for (metric, text) in [
                (catalog::CONTAINER_HEALTH, health(&container.state, &details)),
                (catalog::CONTAINER_IMAGE, details.config.image.as_str()),
                (catalog::CONTAINER_PORTS, &ports(container)),
                (catalog::CONTAINER_ADDRESS, &addresses(&details)),
            ] {
                if !text.is_empty() {
                    self.words.push(Word::of(metric, name, text));
                }
            }
            let restarts = f64::from(details.restart_count);
            self.levels
                .push(Point::of(catalog::CONTAINER_RESTARTS, name, restarts));
            let age = self.made(get, &container.image_id);
            let age = age.and_then(|at| SystemTime::now().duration_since(at).ok());
            self.levels
                .extend(age.map(|t| Point::of(catalog::CONTAINER_IMAGE_AGE, name, float(t.as_secs()))));
            let up = (container.state == "running")
                .then_some(&details.state.started_at)
                .and_then(|at| SystemTime::now().duration_since(moment(at)?).ok());
            self.levels
                .extend(up.map(|t| Point::of(catalog::CONTAINER_UPTIME, name, float(t.as_secs()))));
        }
        self.words
            .push(Word::of(catalog::CONTAINERS_TROUBLE, "", &named(&trouble)));
        Ok(())
    }

    /// When the image was made, if it says so. Nothing else depends on it, so
    /// what fails is only left out until the next time.
    fn made(&mut self, get: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>, id: &str) -> Option<SystemTime> {
        if id.is_empty() {
            return None;
        }
        if let Some(made) = self.images.get(id) {
            return *made;
        }
        let image = match get(&format!("/images/{id}/json")).and_then(|body| parse::<Image>(&body)) {
            Ok(image) => image,
            // Someone took it away while its container was still there.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Image::default(),
            Err(e) => {
                tracing::debug!(error = %e, "Docker does not say how old an image is");
                return None;
            }
        };
        // Some tools write a moment before Docker, so that each build is the same.
        let made = moment(&image.created).filter(|at| *at >= SystemTime::UNIX_EPOCH + DOCKER_BEGAN);
        self.images.insert(id.to_owned(), made);
        made
    }

    /// How much goes through those that run. Nothing else depends on it, so
    /// what fails is only left out.
    fn traffic(&mut self, get: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>) {
        let began = Instant::now();
        let mut found = HashMap::new();
        for (name, id) in &self.running {
            if began.elapsed() >= TRAFFIC_WITHIN {
                break;
            }
            let path = format!("/containers/{id}/stats?stream=false&one-shot=true");
            let stats = match get(&path).and_then(|body| parse::<Stats>(&body)) {
                Ok(stats) => stats,
                // It went away since it was listed.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    tracing::debug!(error = %e, "Docker does not say what goes through containers");
                    break;
                }
            };
            let (at, now) = (Instant::now(), through(&stats));
            if let Some((before, last)) = self.through.get(id) {
                let seconds = at.duration_since(*before).as_secs_f64();
                self.levels.extend(speeds(name, last, &now, seconds));
            }
            found.insert(id.clone(), (at, now));
        }
        self.through = found;
    }

    fn details(
        &mut self,
        get: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>,
        container: &Listed,
        now: Instant,
    ) -> io::Result<Details> {
        let id = &container.id;
        // Its health and its restarts change while it goes on running.
        if let Some((at, state, details)) = self.details.get(id)
            && *state == container.state
            && now.duration_since(*at) < DETAILS_EVERY
        {
            return Ok(details.clone());
        }
        let details = match get(&format!("/containers/{id}/json")) {
            Ok(body) => parse::<Details>(&body)?,
            // It went away since it was listed.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Details::default(),
            Err(e) => return Err(e),
        };
        let kept = (now, container.state.clone(), details.clone());
        self.details.insert(id.clone(), kept);
        Ok(details)
    }
}

/// `web`, as Docker names it, without the slash.
fn name(container: &Listed) -> &str {
    let name = container
        .names
        .first()
        .map_or(container.id.as_str(), String::as_str);
    name.trim_start_matches('/')
}

/// Those that build images come and go.
fn of_a_build(container: &Listed) -> bool {
    let labels = container.labels.as_ref();
    labels.is_some_and(|l| l.contains_key("com.docker.buildx"))
        || name(container).starts_with("buildx_buildkit_")
}

/// What its own health check says.
fn health<'a>(state: &str, details: &'a Details) -> &'a str {
    match details.state.health.as_ref().map(|h| h.status.as_str()) {
        Some(status @ ("healthy" | "unhealthy" | "starting")) if state == "running" => status,
        _ => "none",
    }
}

/// `8080:80, 127.0.0.1:53:53/udp`
fn ports(container: &Listed) -> String {
    let mut found = Vec::new();
    for port in container.ports.iter().flatten() {
        let Some(public) = port.public_port else { continue };
        let ip = match port.ip.as_str() {
            // Every address of the host, of either kind.
            "" | "0.0.0.0" | "::" => String::new(),
            ip if ip.contains(':') => format!("[{ip}]:"),
            ip => format!("{ip}:"),
        };
        let kind = match port.r#type.as_str() {
            "" | "tcp" => String::new(),
            kind => format!("/{kind}"),
        };
        found.push((public, format!("{ip}{public}:{}{kind}", port.private_port)));
    }
    found.sort();
    found.dedup();
    or_none(found.into_iter().take(MOST_PORTS).map(|(_, text)| text))
}

fn addresses(details: &Details) -> String {
    let networks = details.network_settings.networks.iter().flatten();
    or_none(networks.map(|(_, n)| n.address.clone()).filter(|a| !a.is_empty()))
}

fn or_none(all: impl Iterator<Item = String>) -> String {
    let text = all.collect::<Vec<_>>().join(", ");
    if text.is_empty() { "none".to_owned() } else { text }
}

/// Of `2026-12-15T09:30:00.123Z`, as Docker writes it, always in UTC.
fn moment(text: &str) -> Option<SystemTime> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, by: char| -> Option<[u64; 3]> {
        let all: Vec<u64> = text.split(by).map(|n| n.parse().ok()).collect::<Option<_>>()?;
        all.try_into().ok()
    };
    let [year, month, day] = numbers(date, '-')?;
    let [hour, minute, second] = numbers(time.split('.').next()?, ':')?;
    // "0001-01-01" says that it never started.
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years that begin in March, so that a leap day is the last one.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1;
    let seconds = days.checked_sub(719_468)? * 86_400 + hour * 3_600 + minute * 60 + second;
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

fn through(stats: &Stats) -> Through {
    let blocks = stats
        .blkio_stats
        .io_service_bytes_recursive
        .as_deref()
        .unwrap_or_default();
    let disk = |op: &str| {
        let of = blocks.iter().filter(|b| b.op.eq_ignore_ascii_case(op));
        of.fold(0_u64, |sum, b| sum.saturating_add(b.value))
    };
    let network = stats.networks.as_ref().map(|all| {
        all.values().fold((0_u64, 0_u64), |(i, o), t| {
            (i.saturating_add(t.rx_bytes), o.saturating_add(t.tx_bytes))
        })
    });
    Through {
        network,
        disk: (!blocks.is_empty()).then(|| (disk("read"), disk("write"))),
    }
}

/// Between two moments; nothing for a counter that started again.
fn speeds(name: &str, from: &Through, to: &Through, seconds: f64) -> Vec<Point> {
    let network = from.network.zip(to.network);
    let disk = from.disk.zip(to.disk);
    let all = [
        (catalog::CONTAINER_IN, network.map(|(a, b)| (a.0, b.0)), 8.0),
        (catalog::CONTAINER_OUT, network.map(|(a, b)| (a.1, b.1)), 8.0),
        (catalog::CONTAINER_READ, disk.map(|(a, b)| (a.0, b.0)), 1.0),
        (catalog::CONTAINER_WRITTEN, disk.map(|(a, b)| (a.1, b.1)), 1.0),
    ];
    all.into_iter()
        .filter(|_| seconds > 0.0)
        .filter_map(|(metric, counts, times)| {
            let (from, to) = counts?;
            let more = float(to.checked_sub(from)?);
            Some(Point::of(metric, name, more * times / seconds))
        })
        .collect()
}

/// How one is, and whether that is a problem.
fn state(state: &str, details: &Details) -> (String, bool) {
    let policy = details.host_config.restart_policy.name.as_str();
    let code = details.state.exit_code;
    match state {
        "running" => match details.state.health.as_ref().map(|h| h.status.as_str()) {
            Some("unhealthy") => ("unhealthy".to_owned(), true),
            Some("starting") => ("starting".to_owned(), false),
            _ => ("running".to_owned(), false),
        },
        "restarting" => (format!("restarting, exit code {code}"), true),
        "paused" => ("paused".to_owned(), false),
        // Docker would have started it again.
        "exited" | "dead" if matches!(policy, "always" | "unless-stopped") => {
            let why = if details.state.oom_killed {
                "stopped, out of memory".to_owned()
            } else {
                format!("stopped, exit code {code}")
            };
            (why, true)
        }
        // It gave up trying.
        "exited" | "dead" if policy == "on-failure" && code != 0 => {
            (format!("failed, exit code {code}"), true)
        }
        "exited" | "dead" => (format!("ended, exit code {code}"), false),
        // `created` and `removing`.
        other => (other.to_owned(), false),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Used {
    cpu: Option<u64>,
    memory: Option<u64>,
}

/// What a container uses, as the kernel counts it for its control group.
fn used(groups: &Path, id: &str) -> Used {
    let names = [format!("system.slice/docker-{id}.scope"), format!("docker/{id}")];
    let place = |root: PathBuf| names.iter().map(|n| root.join(n)).find(|p| p.is_dir());
    let text = |file: PathBuf| std::fs::read_to_string(file).ok();
    let number = |file: PathBuf| text(file)?.trim().parse::<u64>().ok();
    let of = |file: PathBuf, key: &str| {
        let text = text(file)?;
        let line = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' '));
        line?.trim().parse::<u64>().ok()
    };
    // Files that the kernel can drop at any time do not count, as in `docker stats`.
    let without = |all: Option<u64>, files: Option<u64>| Some(all?.saturating_sub(files.unwrap_or(0)));
    if let Some(dir) = place(groups.to_owned()) {
        return Used {
            cpu: of(dir.join("cpu.stat"), "usage_usec"),
            memory: without(
                number(dir.join("memory.current")),
                of(dir.join("memory.stat"), "inactive_file"),
            ),
        };
    }
    // The old control groups.
    let memory = place(groups.join("memory"));
    Used {
        cpu: place(groups.join("cpuacct"))
            .and_then(|d| number(d.join("cpuacct.usage")))
            .map(|ns| ns / 1000),
        memory: memory.and_then(|d| {
            without(
                number(d.join("memory.usage_in_bytes")),
                of(d.join("memory.stat"), "total_inactive_file"),
            )
        }),
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    serde_json::from_slice(body).map_err(|e| io::Error::other(format!("Docker said something odd: {e}")))
}

/// One question to Docker. It only reads: nothing here can send anything else.
fn get(socket: &Path, path: &str) -> io::Result<Vec<u8>> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    // Version 1.0, so that the answer comes in one piece and ends the connection.
    stream.write_all(format!("GET {path} HTTP/1.0\r\nHost: docker\r\n\r\n").as_bytes())?;
    let mut answer = Vec::new();
    stream.take(LONGEST).read_to_end(&mut answer)?;
    body(&answer).map(<[u8]>::to_vec)
}

fn body(answer: &[u8]) -> io::Result<&[u8]> {
    let odd = || io::Error::other("Docker did not answer as expected");
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(odd)?;
    let (head, body) = answer.split_at(end);
    let head = std::str::from_utf8(head).map_err(|_| odd())?;
    match head.split_whitespace().nth(1) {
        Some("200") => Ok(&body[4..]),
        Some("404") => Err(io::ErrorKind::NotFound.into()),
        code => Err(io::Error::other(format!(
            "Docker said {}",
            code.unwrap_or("nothing")
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_that_should_run_are_told() -> io::Result<()> {
        let list = r#"[
            {"Id": "a1", "ImageID": "sha256:i1", "Names": ["/web"], "State": "running", "Labels": {}, "Ports": [
                {"IP": "0.0.0.0", "PrivatePort": 80, "PublicPort": 8080, "Type": "tcp"},
                {"IP": "::", "PrivatePort": 80, "PublicPort": 8080, "Type": "tcp"},
                {"IP": "127.0.0.1", "PrivatePort": 53, "PublicPort": 53, "Type": "udp"},
                {"PrivatePort": 443, "Type": "tcp"}]},
            {"Id": "a2", "ImageID": "sha256:i2", "Names": ["/mailer"], "State": "restarting"},
            {"Id": "a3", "Names": ["/once"], "State": "exited", "Labels": null},
            {"Id": "a4", "Names": ["/cache"], "State": "exited"},
            {"Id": "a5", "ImageID": "sha256:i1", "Names": ["/api"], "State": "running"},
            {"Id": "a6", "Names": ["/buildx_buildkit_x0"], "State": "exited"},
            {"Id": "a7", "Names": ["/gone"], "State": "running"}]"#;
        let mut asked = Vec::new();
        let mut get = |path: &str| {
            asked.push(path.to_owned());
            let id = path.trim_start_matches("/containers/").trim_end_matches("/json");
            Ok(match id {
                "a1" => r#"{"State": {"Health": {"Status": "healthy"}, "StartedAt": "2026-01-01T00:00:00.5Z"}, "Config": {"Image": "nginx:1.29", "Env": ["PASSWORD=secret"]},
                    "NetworkSettings": {"Networks": {"back": {"IPAddress": "172.20.0.2"}, "front": {"IPAddress": "172.21.0.2"}, "none": {"IPAddress": ""}}}, "RestartCount": 2, "HostConfig": {"RestartPolicy": {"Name": "always"}}}"#,
                "a2" => r#"{"State": {"ExitCode": 1}, "RestartCount": 7, "HostConfig": {"RestartPolicy": {"Name": "always"}}}"#,
                "a3" => r#"{"State": {"ExitCode": 0}, "HostConfig": {"RestartPolicy": {"Name": "no"}}}"#,
                "a4" => r#"{"State": {"ExitCode": 137, "OOMKilled": true}, "HostConfig": {"RestartPolicy": {"Name": "unless-stopped"}}}"#,
                "a5" => r#"{"State": {"Health": {"Status": "unhealthy"}}}"#,
                "a7" => return Err(io::ErrorKind::NotFound.into()),
                "/images/sha256:i1" => r#"{"Created": "2025-01-01T00:00:00.5Z", "Config": {"Env": ["PASSWORD=secret"]}}"#,
                "/images/sha256:i2" => r#"{"Created": "1980-01-01T00:00:01Z"}"#,
                _ => list,
            }
            .as_bytes()
            .to_vec())
        };
        let mut docker = Docker::new(true);
        let now = Instant::now();
        docker.ask(&mut get, now)?;
        let states = [catalog::CONTAINER_STATE, catalog::CONTAINERS_TROUBLE];
        let words: Vec<(&str, &str)> = docker
            .words
            .iter()
            .filter(|w| states.contains(&w.metric))
            .map(|w| (w.instance.as_str(), w.text.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                ("api", "unhealthy"),
                ("cache", "stopped, out of memory"),
                ("gone", "running"),
                ("mailer", "restarting, exit code 1"),
                ("once", "ended, exit code 0"),
                ("web", "running"),
                (
                    "",
                    "api (unhealthy), cache (stopped, out of memory), mailer (restarting, exit code 1)"
                ),
            ]
        );
        let level = |metric, name: &str| {
            let of = |p: &&Point| p.metric == metric && p.instance == name;
            docker.levels.iter().find(of).map(|p| p.value)
        };
        assert_eq!(level(catalog::CONTAINER_RESTARTS, "web"), Some(2.0));
        assert!(level(catalog::CONTAINER_UPTIME, "web").is_some_and(|s| s > 86_400.0));
        assert_eq!(level(catalog::CONTAINER_UPTIME, "cache"), None);
        let old = ["web", "api"].map(|name| level(catalog::CONTAINER_IMAGE_AGE, name));
        assert!(
            old.iter().all(|s| s.is_some_and(|s| s > 365.0 * 86_400.0)),
            "{old:?}"
        );
        assert_eq!(level(catalog::CONTAINER_IMAGE_AGE, "mailer"), None);
        let word = |metric, name: &str| {
            let of = |w: &&Word| w.metric == metric && w.instance == name;
            docker.words.iter().find(of).map(|w| w.text.as_str())
        };
        for (metric, web, api, mailer) in [
            (catalog::CONTAINER_HEALTH, "healthy", "unhealthy", "none"),
            (
                catalog::CONTAINER_PORTS,
                "127.0.0.1:53:53/udp, 8080:80",
                "none",
                "none",
            ),
            (
                catalog::CONTAINER_ADDRESS,
                "172.20.0.2, 172.21.0.2",
                "none",
                "none",
            ),
        ] {
            let said = ["web", "api", "mailer"].map(|name| word(metric, name));
            assert_eq!(said, [Some(web), Some(api), Some(mailer)], "{}", metric.name);
        }
        assert_eq!(word(catalog::CONTAINER_IMAGE, "web"), Some("nginx:1.29"));
        assert_eq!(word(catalog::CONTAINER_IMAGE, "api"), None);
        assert!(docker.words.iter().all(|w| !w.text.contains("secret")));
        assert_eq!(docker.running.len(), 3);
        // The details are not asked for again right away.
        docker.ask(&mut get, now + EVERY)?;
        assert_eq!(asked.len(), 1 + 6 + 2 + 1);
        Ok(())
    }

    #[test]
    fn what_goes_through_one_is_a_speed() -> io::Result<()> {
        let said = [
            r#"{"networks": {"eth0": {"rx_bytes": 100, "tx_bytes": 9}, "eth1": {"rx_bytes": 5}},
                "blkio_stats": {"io_service_bytes_recursive": [{"op": "read", "value": 1}, {"op": "Write", "value": 50}, {"op": "Total", "value": 51}]}}"#,
            r#"{"networks": {"eth0": {"rx_bytes": 1100, "tx_bytes": 4}, "eth1": {"rx_bytes": 5}},
                "blkio_stats": {"io_service_bytes_recursive": [{"op": "write", "value": 70}, {"op": "read", "value": 1}, {"op": "write", "value": 80}]}}"#,
        ];
        let [a, b] = said.map(|s| parse::<Stats>(s.as_bytes()).map(|s| through(&s)));
        let found: Vec<_> = speeds("web", &a?, &b?, 10.0)
            .into_iter()
            .map(|p| (p.metric.name, p.value))
            .collect();
        // What it sent went back: it started again.
        assert_eq!(
            found,
            [
                ("container_in", 800.0),
                ("container_read", 0.0),
                ("container_written", 10.0)
            ]
        );
        // In the host's network, and on a disk that says nothing.
        let host = through(&parse(
            br#"{"blkio_stats": {"io_service_bytes_recursive": null}}"#,
        )?);
        assert_eq!(host, Through::default());
        assert!(speeds("web", &host, &host, 0.0).is_empty());
        Ok(())
    }

    #[test]
    fn moments_are_read() {
        let seconds = |text| {
            let since = moment(text)?.duration_since(UNIX_EPOCH).ok()?;
            Some(since.as_secs())
        };
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2024-02-29T23:59:59.123456789Z"), Some(1_709_251_199));
        assert_eq!(seconds("2026-12-28T14:38:56.164821464Z"), Some(1_798_468_736));
        for odd in [
            "0001-01-01T00:00:00Z",
            "",
            "2026-13-01T00:00:00Z",
            "2026-12-28T14:38:56+01:00",
        ] {
            assert_eq!(seconds(odd), None, "{odd}");
        }
    }

    #[test]
    fn it_is_off_until_it_is_turned_on() -> io::Result<()> {
        let found = Docker::default().read(Instant::now())?;
        assert!(found.words.is_empty() && found.levels.is_empty());
        Ok(())
    }

    #[test]
    fn both_kinds_of_control_groups_are_read() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let write = |file: &str, text: &str| {
            let file = dir.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
            std::fs::write(file, text)
        };
        write(
            "system.slice/docker-a1.scope/cpu.stat",
            "usage_usec 5000\nuser_usec 1\n",
        )?;
        write("system.slice/docker-a1.scope/memory.current", "900\n")?;
        write(
            "system.slice/docker-a1.scope/memory.stat",
            "anon 1\ninactive_file 300\n",
        )?;
        write("cpuacct/docker/b2/cpuacct.usage", "7000000\n")?;
        write("memory/docker/b2/memory.usage_in_bytes", "800\n")?;
        let is = |cpu, memory| Used { cpu, memory };
        assert_eq!(used(dir.path(), "a1"), is(Some(5000), Some(600)));
        assert_eq!(used(dir.path(), "b2"), is(Some(7000), Some(800)));
        assert_eq!(used(dir.path(), "c3"), is(None, None));
        Ok(())
    }

    #[test]
    fn answers_are_taken_apart() {
        assert_eq!(body(b"HTTP/1.0 200 OK\r\nA: b\r\n\r\n[]").ok(), Some(&b"[]"[..]));
        let gone = body(b"HTTP/1.0 404 Not Found\r\n\r\n{}").map_err(|e| e.kind());
        assert_eq!(gone, Err(io::ErrorKind::NotFound));
        assert!(body(b"HTTP/1.0 500 Oops\r\n\r\n").is_err());
        assert!(body(b"nonsense").is_err());
    }
}
