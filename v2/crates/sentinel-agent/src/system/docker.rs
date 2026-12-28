//! Containers of Docker, when an administrator turned this on: whoever may
//! talk to Docker can become root, so nothing here runs before that.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
/// More than this many is nothing for a person.
const MOST: usize = 100;
/// An answer longer than this is not read.
const LONGEST: u64 = 16 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    id: String,
    #[serde(default)]
    names: Vec<String>,
    /// `running`, `exited`, `restarting` and so on.
    state: String,
    #[serde(default)]
    labels: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Details {
    state: State,
    restart_count: u32,
    host_config: HostConfig,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct State {
    exit_code: i64,
    #[serde(rename = "OOMKilled")]
    oom_killed: bool,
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

/// What was found the last time.
#[derive(Debug, Default)]
pub struct Docker {
    on: bool,
    asked: Option<Instant>,
    details: HashMap<String, (Instant, String, Details)>,
    /// Those that run, by name, with their identity.
    running: BTreeMap<String, String>,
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
            self.ask(&mut |path| get(Path::new(SOCKET), path), now)?;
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
            let restarts = f64::from(details.restart_count);
            self.levels
                .push(Point::of(catalog::CONTAINER_RESTARTS, name, restarts));
        }
        self.words
            .push(Word::of(catalog::CONTAINERS_TROUBLE, "", &named(&trouble)));
        Ok(())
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
            {"Id": "a1", "Names": ["/web"], "State": "running", "Labels": {}},
            {"Id": "a2", "Names": ["/mailer"], "State": "restarting"},
            {"Id": "a3", "Names": ["/once"], "State": "exited", "Labels": null},
            {"Id": "a4", "Names": ["/cache"], "State": "exited"},
            {"Id": "a5", "Names": ["/api"], "State": "running"},
            {"Id": "a6", "Names": ["/buildx_buildkit_x0"], "State": "exited"},
            {"Id": "a7", "Names": ["/gone"], "State": "running"}]"#;
        let mut asked = Vec::new();
        let mut get = |path: &str| {
            asked.push(path.to_owned());
            let id = path.trim_start_matches("/containers/").trim_end_matches("/json");
            Ok(match id {
                "a1" => r#"{"State": {"Health": {"Status": "healthy"}}, "RestartCount": 2, "HostConfig": {"RestartPolicy": {"Name": "always"}}}"#,
                "a2" => r#"{"State": {"ExitCode": 1}, "RestartCount": 7, "HostConfig": {"RestartPolicy": {"Name": "always"}}}"#,
                "a3" => r#"{"State": {"ExitCode": 0}, "HostConfig": {"RestartPolicy": {"Name": "no"}}}"#,
                "a4" => r#"{"State": {"ExitCode": 137, "OOMKilled": true}, "HostConfig": {"RestartPolicy": {"Name": "unless-stopped"}}}"#,
                "a5" => r#"{"State": {"Health": {"Status": "unhealthy"}}}"#,
                "a7" => return Err(io::ErrorKind::NotFound.into()),
                _ => list,
            }
            .as_bytes()
            .to_vec())
        };
        let mut docker = Docker::new(true);
        let now = Instant::now();
        docker.ask(&mut get, now)?;
        let words: Vec<(&str, &str)> = docker
            .words
            .iter()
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
        assert_eq!(docker.levels[5].value, 2.0);
        assert_eq!(docker.running.len(), 3);
        // The details are not asked for again right away.
        docker.ask(&mut get, now + EVERY)?;
        assert_eq!(asked.len(), 1 + 6 + 1);
        Ok(())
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
