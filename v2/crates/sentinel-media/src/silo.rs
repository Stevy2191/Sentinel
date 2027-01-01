//! Silo (siloserver.org), under `/api/v2`. Everything here can be read with a
//! key that has only the permission `admin:monitor:read`. Silo is not finished
//! yet, so every field may be missing: that is "not reported".

use std::time::{Duration, Instant};

use jiff::{Timestamp, ToSpan, tz::TimeZone};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{About, Answer, Client, MediaError, Method, Server, Stream, Watched, clean, given};

/// The permission that a key needs.
pub const PERMISSION: &str = "admin:monitor:read";

/// So many of each are kept.
const MAX_STREAMS: usize = 200;
const MAX_LIBRARIES: usize = 200;
const MAX_NODES: usize = 200;
const MAX_DISKS: usize = 50;
const MAX_GPUS: usize = 16;

const MB: f64 = 1024.0 * 1024.0;
const GB: f64 = 1024.0 * MB;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct List<T> {
    items: Vec<T>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Info {
    server_version: String,
    api_major: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Status {
    started_at: String,
    restart_required: Option<bool>,
    health: Option<Health>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Health {
    postgres: Part,
    redis: Part,
    errors_24h: Option<f64>,
    warnings_24h: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Part {
    configured: bool,
    ok: Option<bool>,
    latency_ms: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Resources {
    available: bool,
    stale: bool,
    system: Option<System>,
    gpu: Vec<Gpu>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct System {
    cpu_pct: Option<f64>,
    load1: Option<f64>,
    mem_used_mb: Option<f64>,
    mem_total_mb: Option<f64>,
    disks: Vec<Disk>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Disk {
    role: String,
    used_gb: f64,
    total_gb: f64,
    unavailable: bool,
    scratch: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Gpu {
    device: String,
    video_busy_pct: Option<f64>,
    render_busy_pct: Option<f64>,
    total_busy_pct: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Session {
    username: String,
    profile_name: String,
    media_title: String,
    series_title: String,
    season_number: Option<u32>,
    episode_number: Option<u32>,
    client_name: String,
    client_label: String,
    play_method: String,
    effective_play_method: String,
    source_video_resolution: String,
    target_resolution: String,
    stream_bitrate_kbps: Option<f64>,
    position_seconds: Option<f64>,
    file_duration: Option<f64>,
    is_paused: bool,
    stream_location: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Play {
    username: String,
    profile_name: String,
    media_title: String,
    series_title: Option<String>,
    season_number: Option<u32>,
    episode_number: Option<u32>,
    client_name: Option<String>,
    play_method: Option<String>,
    started_at: String,
    duration_seconds: Option<f64>,
    measured: bool,
    played_seconds: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Series {
    points: Vec<Point>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Point {
    t: String,
    egress_kbps: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Node {
    name: String,
    enabled: bool,
    healthy: bool,
    active_jobs: Option<f64>,
    drain_state: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Insights {
    libraries: Vec<Library>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Library {
    name: String,
    titles: Option<f64>,
    added_titles: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Problems {
    totals: Option<Totals>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Totals {
    problems: Option<f64>,
}

/// Only to count them: the names and e-mail addresses are not read.
#[derive(Debug, Deserialize)]
struct User {}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Users {
    items: Vec<User>,
    page: Page,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Page {
    has_more: bool,
}

async fn get<T: DeserializeOwned>(client: &Client, server: &Server, path: &str) -> Result<T, MediaError> {
    let key = zeroize::Zeroizing::new(format!("Bearer {}", server.key.trim()));
    let path = format!("api/v2/{path}");
    client.get(server, &path, ("authorization", key.as_str())).await
}

pub(crate) async fn about(client: &Client, server: &Server) -> Result<About, MediaError> {
    let info: Info = get(client, server, "system/info").await.map_err(|e| match e {
        MediaError::Missing | MediaError::Odd(_) => {
            MediaError::Odd("Something answers there, but it is not Silo.".to_owned())
        }
        e => e,
    })?;
    if info.api_major.is_none() {
        return Err(MediaError::Odd(
            "Something answers there, but it is not Silo.".to_owned(),
        ));
    }
    let _: Status = get(client, server, "admin/server/status").await?;
    // One that can do more may read this too.
    let more: Result<serde::de::IgnoredAny, MediaError> = get(client, server, "admin/stats").await;
    Ok(About {
        version: given(&info.server_version),
        read_only: match more {
            Ok(_) => Some(false),
            Err(MediaError::Forbidden) => Some(true),
            Err(_) => None,
        },
    })
}

pub(crate) async fn now(client: &Client, server: &Server) -> Result<Answer, MediaError> {
    let start = Instant::now();
    let status: Status = get(client, server, "admin/server/status").await?;
    let mut answer = Answer {
        time: start.elapsed(),
        ..Answer::default()
    };
    let (resources, sessions, series, nodes) = tokio::join!(
        get::<Resources>(client, server, "admin/system/resources"),
        get::<List<Session>>(client, server, "admin/sessions?limit=200"),
        get::<Series>(client, server, "admin/stats/timeseries?hours=1"),
        get::<List<Node>>(client, server, "admin/nodes/summary?limit=200"),
    );
    of_status(&mut answer, &status, Timestamp::now());
    if let Some(r) = answer.part("CPU, memory and disks", resources) {
        of_resources(&mut answer, &r);
    }
    if let Some(s) = answer.part("who is watching", sessions) {
        of_sessions(&mut answer, &s.items);
    }
    if let Some(s) = answer.part("the bandwidth", series) {
        of_series(&mut answer, &s);
    }
    if let Some(n) = answer.part("its nodes", nodes) {
        of_nodes(&mut answer, &n.items);
    }
    Ok(answer)
}

pub(crate) async fn seldom(client: &Client, server: &Server) -> Answer {
    let mut answer = Answer::default();
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    let yesterday = today.checked_sub(1.day()).unwrap_or(today);
    let lately = format!("admin/insights/problems?range=custom&from_date={yesterday}&to_date={today}&tz=UTC");
    let (info, library, lately, month, users) = tokio::join!(
        get::<Info>(client, server, "system/info"),
        get::<Insights>(client, server, "admin/insights/library?range=30d"),
        get::<Problems>(client, server, &lately),
        get::<Problems>(client, server, "admin/insights/problems?range=30d"),
        get::<Users>(client, server, "admin/users?limit=200"),
    );
    if let Some(version) = answer
        .part("its version", info)
        .and_then(|i| given(&i.server_version))
    {
        answer.word("media_version", "", version);
    }
    if let Some(l) = answer.part("its libraries", library) {
        of_libraries(&mut answer, &l.libraries);
    }
    for (metric, name, got) in [
        ("media_playback_problems", "playback problems", lately),
        (
            "media_playback_problems_month",
            "playback problems of the month",
            month,
        ),
    ] {
        if let Some(n) = answer.part(name, got).and_then(|p| p.totals?.problems) {
            answer.number(metric, "", "", n);
        }
    }
    // More than a page of them is not worth asking on for.
    if let Some(u) = answer.part("its users", users).filter(|u| !u.page.has_more) {
        answer.number("media_users", "", "", count(u.items.len()));
    }
    answer
}

pub(crate) async fn watching(client: &Client, server: &Server) -> Result<Vec<Stream>, MediaError> {
    let path = format!("admin/sessions?limit={MAX_STREAMS}");
    let sessions: List<Session> = get(client, server, &path).await?;
    Ok(sessions.items.iter().take(MAX_STREAMS).map(stream).collect())
}

pub(crate) async fn watched(
    client: &Client,
    server: &Server,
    limit: u16,
) -> Result<Vec<Watched>, MediaError> {
    let path = format!("admin/playback-history?limit={limit}");
    let plays: List<Play> = get(client, server, &path).await?;
    let plays = plays.items.iter().take(usize::from(limit));
    Ok(plays.map(watched_of).collect())
}

#[allow(clippy::cast_precision_loss, reason = "a few hundred at most")]
fn count(n: usize) -> f64 {
    n as f64
}

fn of_status(answer: &mut Answer, status: &Status, now: Timestamp) {
    if let Ok(started) = status.started_at.parse::<Timestamp>() {
        let up = now.duration_since(started).as_secs_f64().max(0.0).floor();
        answer.number("media_uptime", "", "s", up);
    }
    if let Some(wanted) = status.restart_required {
        answer.word("media_restart_needed", "", if wanted { "yes" } else { "no" });
    }
    let Some(health) = &status.health else { return };
    let mut down = Vec::new();
    let mut known = false;
    for (name, part) in [("PostgreSQL", &health.postgres), ("Redis", &health.redis)] {
        let Some(ok) = part.ok.filter(|_| part.configured) else {
            continue;
        };
        known = true;
        answer.word("media_part_state", name, if ok { "running" } else { "stopped" });
        if !ok {
            down.push(name);
        } else if let Some(ms) = part.latency_ms {
            answer.number("media_part_ms", name, "ms", ms).graphed();
        }
    }
    if known {
        let down = if down.is_empty() {
            "none".to_owned()
        } else {
            down.join(", ")
        };
        answer.word("media_parts_down", "", down);
    }
    if let Some(n) = health.errors_24h {
        answer.number("media_errors", "", "", n).graphed();
    }
    if let Some(n) = health.warnings_24h {
        answer.number("media_warnings", "", "", n);
    }
}

fn of_resources(answer: &mut Answer, resources: &Resources) {
    // An old sample says nothing about now, and none is not zero load.
    let Some(system) = resources
        .system
        .as_ref()
        .filter(|_| resources.available && !resources.stale)
    else {
        return;
    };
    if let Some(cpu) = system.cpu_pct {
        answer.number("media_cpu_pct", "", "%", cpu).graphed();
    }
    if let Some(load) = system.load1 {
        answer.number("media_load_1", "", "", load);
    }
    if let (Some(used), Some(total)) = (system.mem_used_mb, system.mem_total_mb.filter(|t| *t > 0.0)) {
        answer
            .number("media_memory_pct", "", "%", percent(used, total))
            .graphed();
        answer.number("media_memory_used", "", "B", used * MB);
        answer.number("media_memory_total", "", "B", total * MB);
    }
    for disk in system.disks.iter().take(MAX_DISKS) {
        if disk.unavailable || disk.total_gb <= 0.0 {
            continue;
        }
        let name = disk_name(disk);
        answer
            .number(
                "media_storage_pct",
                &name,
                "%",
                percent(disk.used_gb, disk.total_gb),
            )
            .graphed();
        answer.number("media_storage_used", &name, "B", (disk.used_gb * GB).round());
        answer.number("media_storage_total", &name, "B", (disk.total_gb * GB).round());
    }
    for gpu in resources.gpu.iter().take(MAX_GPUS) {
        let busy = [gpu.total_busy_pct, gpu.video_busy_pct, gpu.render_busy_pct];
        if let Some(busy) = busy.into_iter().flatten().reduce(f64::max) {
            // `/dev/dri/renderD128`
            let name = gpu.device.rsplit('/').next().unwrap_or_default();
            answer.number("media_gpu_pct", name, "%", busy).graphed();
        }
    }
}

/// With two decimals.
fn percent(part: f64, whole: f64) -> f64 {
    (part / whole * 10_000.0).round() / 100.0
}

/// Silo does not tell where a disk is, only what it is for: `scratch` for
/// converting, and `library-1` and on for the media.
fn disk_name(disk: &Disk) -> String {
    match disk.role.strip_prefix("library-") {
        _ if disk.scratch || disk.role == "scratch" => "Converting".to_owned(),
        Some("1") => "Media".to_owned(),
        Some(n) => format!("Media {n}"),
        None => given(&disk.role).unwrap_or_else(|| "Disk".to_owned()),
    }
}

fn method(session: &Session) -> Option<Method> {
    let said = [&session.effective_play_method, &session.play_method];
    way(said.into_iter().find(|m| !m.is_empty())?)
}

fn way(word: &str) -> Option<Method> {
    match word {
        "direct" => Some(Method::Direct),
        "remux" => Some(Method::Repacked),
        "direct_stream" => Some(Method::Sound),
        "transcode" => Some(Method::Converted),
        _ => None,
    }
}

fn of_sessions(answer: &mut Answer, sessions: &[Session]) {
    let streams: Vec<Stream> = sessions.iter().take(MAX_STREAMS).map(stream).collect();
    let converted = streams.iter().filter(|s| s.method == Some(Method::Converted));
    let converted = count(converted.count());
    answer
        .number("media_streams", "", "", count(sessions.len()))
        .graphed();
    answer.number("media_converted", "", "", converted).graphed();
    answer.streams = Some(streams);
}

fn stream(s: &Session) -> Stream {
    Stream {
        who: given(&s.profile_name).unwrap_or_else(|| clean(&s.username)),
        title: clean(&s.media_title),
        show: given(&s.series_title),
        episode: s.season_number.zip(s.episode_number),
        player: given(&s.client_name).unwrap_or_else(|| clean(&s.client_label)),
        method: method(s),
        picture: (given(&s.source_video_resolution), given(&s.target_resolution)),
        bandwidth: s.stream_bitrate_kbps.map(|k| k * 1000.0),
        position: time(s.position_seconds),
        length: time(s.file_duration),
        paused: s.is_paused,
        local: match s.stream_location.as_str() {
            "local" => Some(true),
            "remote" => Some(false),
            _ => None,
        },
    }
}

fn time(seconds: Option<f64>) -> Option<Duration> {
    Duration::try_from_secs_f64(seconds?).ok()
}

fn watched_of(p: &Play) -> Watched {
    Watched {
        who: given(&p.profile_name).unwrap_or_else(|| clean(&p.username)),
        title: clean(&p.media_title),
        show: p.series_title.as_deref().and_then(given),
        episode: p.season_number.zip(p.episode_number),
        player: p.client_name.as_deref().map(clean).unwrap_or_default(),
        method: p.play_method.as_deref().and_then(way),
        started: p.started_at.parse().ok().map(Timestamp::as_second),
        played: time(p.played_seconds).filter(|_| p.measured),
        length: time(p.duration_seconds),
    }
}

/// What went out in the last whole minute, and on average in the last five:
/// players fetch ahead and then pause, so that one minute is often 0. The
/// newest point may still lack what some of the servers sent.
fn of_series(answer: &mut Answer, series: &Series) {
    let newest = usize::from(series.points.len() > 1);
    let mut whole = series.points.iter().rev().skip(newest).peekable();
    let Some(last) = whole.peek() else { return };
    if let Some(kbps) = last.egress_kbps {
        answer
            .number("media_bandwidth", "", "bps", kbps * 1000.0)
            .graphed();
    }
    // Minutes that Silo did not measure are missing, and are not 0.
    let Ok(end) = last.t.parse::<Timestamp>() else {
        return;
    };
    let recent = whole.take_while(|p| {
        let t = p.t.parse::<Timestamp>();
        t.is_ok_and(|t| end.duration_since(t).as_secs() < 5 * 60)
    });
    let sent: Vec<f64> = recent.filter_map(|p| p.egress_kbps).collect();
    if !sent.is_empty() {
        let average = sent.iter().sum::<f64>() / count(sent.len());
        answer.number("media_bandwidth_5m", "", "bps", (average * 1000.0).round());
    }
}

/// Other machines that convert or pass on for this server.
fn of_nodes(answer: &mut Answer, nodes: &[Node]) {
    for node in nodes.iter().take(MAX_NODES) {
        let Some(name) = given(&node.name) else { continue };
        let state = match (node.enabled, node.drain_state.as_str(), node.healthy) {
            (false, ..) => "off",
            (_, "draining" | "drained", _) => "being emptied",
            (.., true) => "running",
            (.., false) => "stopped",
        };
        answer.word("media_node_state", &name, state);
        if let Some(jobs) = node.active_jobs {
            answer.number("media_node_jobs", &name, "", jobs).graphed();
        }
    }
}

fn of_libraries(answer: &mut Answer, libraries: &[Library]) {
    for library in libraries.iter().take(MAX_LIBRARIES) {
        let Some(name) = given(&library.name) else {
            continue;
        };
        if let Some(n) = library.titles {
            answer.number("media_titles", &name, "", n).graphed();
        }
        if let Some(n) = library.added_titles {
            answer.number("media_added", &name, "", n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Is, Value};

    /// What a Silo server said (commit d5b08d2b), with other names.
    macro_rules! recorded {
        ($name:literal) => {
            of(include_str!(concat!("../recorded/silo/", $name, ".json")))
        };
    }

    fn of<T: DeserializeOwned>(json: &str) -> T {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {json}"))
    }

    fn said(answer: &Answer) -> Vec<String> {
        let line = |v: &Value| {
            let is = match &v.is {
                Is::Number(n) => format!("{n}{}", v.unit),
                Is::Word(w) => w.clone(),
            };
            let which = if v.instance.is_empty() {
                String::new()
            } else {
                format!("[{}]", v.instance)
            };
            let graph = if v.graph { " graph" } else { "" };
            format!("{}{which} {is}{graph}", v.metric.trim_start_matches("media_"))
        };
        answer.values.iter().map(line).collect()
    }

    #[test]
    fn how_the_server_is() {
        let mut a = Answer::default();
        let now = "2026-12-29T02:37:12Z".parse().unwrap_or(Timestamp::UNIX_EPOCH);
        of_status(&mut a, &recorded!("status"), now);
        assert_eq!(
            said(&a),
            [
                "uptime 3599s",
                "restart_needed no",
                "part_state[PostgreSQL] running",
                "part_ms[PostgreSQL] 0.13ms graph",
                "part_state[Redis] running",
                "part_ms[Redis] 0.17ms graph",
                "parts_down none",
                "errors 1 graph",
                "warnings 8",
            ]
        );
        let mut a = Answer::default();
        of_resources(&mut a, &recorded!("resources"));
        let lines = said(&a);
        // The folder of the only library had not been measured yet.
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("storage_pct")).count(),
            1,
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.starts_with("storage_pct[Converting] 34")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.starts_with("memory_pct 4.12% graph")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_part_that_stopped_is_named() {
        let mut a = Answer::default();
        let status = r#"{"restart_required": true, "health": {
            "postgres": {"configured": true, "ok": true}, "redis": {"configured": true, "ok": false}}}"#;
        of_status(&mut a, &of(status), Timestamp::UNIX_EPOCH);
        assert_eq!(
            said(&a),
            [
                "restart_needed yes",
                "part_state[PostgreSQL] running",
                "part_state[Redis] stopped",
                "parts_down Redis"
            ]
        );
        // One that nobody set up is not down.
        let mut a = Answer::default();
        let status = r#"{"health": {"postgres": {"configured": true, "ok": true}, "redis": {"configured": false, "ok": false}}}"#;
        of_status(&mut a, &of(status), Timestamp::UNIX_EPOCH);
        assert_eq!(said(&a), ["part_state[PostgreSQL] running", "parts_down none"]);
    }

    #[test]
    fn who_is_watching() {
        let mut a = Answer::default();
        of_sessions(
            &mut a,
            &of::<List<Session>>(include_str!("../recorded/silo/sessions.json")).items,
        );
        assert_eq!(said(&a), ["streams 1 graph", "converted 1 graph"]);
        let streams = a.streams.unwrap_or_default();
        assert_eq!(
            streams,
            [Stream {
                who: "Robin".to_owned(),
                title: "Example One".to_owned(),
                show: None,
                episode: None,
                player: "Test Player".to_owned(),
                method: Some(Method::Converted),
                picture: (Some("720p".to_owned()), Some("480p".to_owned())),
                bandwidth: Some(378_000.0),
                position: Some(Duration::from_secs(1)),
                length: Some(Duration::from_mins(5)),
                paused: false,
                local: Some(true),
            }]
        );
        // Nobody is nobody, and not "did not say".
        let mut a = Answer::default();
        of_sessions(&mut a, &[]);
        assert_eq!(a.streams, Some(Vec::new()));
    }

    #[test]
    fn an_episode_and_odd_numbers() {
        let s: Session = of(
            r#"{"username": "sam", "media_title": "The One\n", "series_title": "Sample Show",
            "season_number": 2, "episode_number": 4, "play_method": "new_way", "position_seconds": -5}"#,
        );
        let s = stream(&s);
        assert_eq!((s.who.as_str(), s.title.as_str()), ("sam", "The One"));
        assert_eq!(
            (s.show.as_deref(), s.episode),
            (Some("Sample Show"), Some((2, 4)))
        );
        assert_eq!((s.method, s.position, s.local), (None, None, None));
    }

    #[test]
    fn what_was_watched() {
        let plays: List<Play> = recorded!("history");
        let got: Vec<Watched> = plays.items.iter().map(watched_of).collect();
        assert_eq!(
            got[0],
            Watched {
                who: "Robin".to_owned(),
                title: "Example One".to_owned(),
                show: None,
                episode: None,
                player: "Test Player".to_owned(),
                method: Some(Method::Converted),
                started: Some(1_798_508_256),
                played: Some(Duration::ZERO),
                length: Some(Duration::from_mins(5)),
            }
        );
        // Not measured is not "nothing", and what is missing stays away.
        let p: Play = of(
            r#"{"username": "sam", "media_title": "The One", "series_title": "Sample Show", "season_number": 2,
            "episode_number": 3, "client_name": null, "play_method": null, "played_seconds": 0, "measured": false}"#,
        );
        let w = watched_of(&p);
        assert_eq!((w.who.as_str(), w.episode), ("sam", Some((2, 3))));
        assert_eq!((w.method, w.started, w.played), (None, None, None));
    }

    #[test]
    fn the_last_whole_minute_counts() {
        let sent = |json: &str| {
            let mut a = Answer::default();
            of_series(&mut a, &of(json));
            said(&a)
        };
        let both = r#"{"points": [{"egress_kbps": 1}, {"egress_kbps": 12000}, {"egress_kbps": 90}]}"#;
        assert_eq!(sent(both), ["bandwidth 12000000bps graph"]);
        assert_eq!(
            sent(r#"{"points": [{"egress_kbps": 5}]}"#),
            ["bandwidth 5000bps graph"]
        );
        assert!(sent(r#"{"points": []}"#).is_empty() && sent("{}").is_empty());
        let mut a = Answer::default();
        of_series(&mut a, &recorded!("timeseries"));
        assert_eq!(said(&a), ["bandwidth 0bps graph", "bandwidth_5m 1000bps"]);
    }

    #[test]
    fn a_pause_is_not_nothing_over_five_minutes() {
        let sent = |minutes: &[(u32, u32)]| {
            let point = |(t, kbps): &(u32, u32)| {
                format!(r#"{{"t": "2026-12-29T01:{t:02}:00.000Z", "egress_kbps": {kbps}}}"#)
            };
            let points: Vec<String> = minutes.iter().map(point).collect();
            let mut a = Answer::default();
            of_series(&mut a, &of(&format!(r#"{{"points": [{}]}}"#, points.join(","))));
            said(&a)
        };
        // Minute 10 is too old, and 16 is not complete yet.
        let paused = [
            (10, 9000),
            (11, 10_000),
            (12, 0),
            (13, 0),
            (14, 0),
            (15, 0),
            (16, 700),
        ];
        assert_eq!(sent(&paused), ["bandwidth 0bps graph", "bandwidth_5m 2000000bps"]);
        // A minute that is missing does not count as 0.
        let gap = [(3, 9000), (12, 4000), (15, 2000), (16, 0)];
        assert_eq!(
            sent(&gap),
            ["bandwidth 2000000bps graph", "bandwidth_5m 3000000bps"]
        );
    }

    #[test]
    fn libraries_nodes_and_cards() {
        let mut a = Answer::default();
        of_libraries(
            &mut a,
            &of::<Insights>(include_str!("../recorded/silo/library.json")).libraries,
        );
        assert_eq!(said(&a), ["titles[Movies] 2 graph", "added[Movies] 2"]);

        let mut a = Answer::default();
        let nodes = r#"{"items": [
            {"name": "gpu-01", "enabled": true, "healthy": true, "active_jobs": 2, "drain_state": "none"},
            {"name": "gpu-02", "enabled": true, "healthy": false, "drain_state": "none"},
            {"name": "gpu-03", "enabled": true, "healthy": true, "drain_state": "draining"},
            {"name": "gpu-04", "enabled": false}, {"name": ""}]}"#;
        of_nodes(&mut a, &of::<List<Node>>(nodes).items);
        assert_eq!(
            said(&a),
            [
                "node_state[gpu-01] running",
                "node_jobs[gpu-01] 2 graph",
                "node_state[gpu-02] stopped",
                "node_state[gpu-03] being emptied",
                "node_state[gpu-04] off",
            ]
        );
        assert!(
            of::<List<Node>>(include_str!("../recorded/silo/nodes.json"))
                .items
                .is_empty()
        );

        let mut a = Answer::default();
        let more = r#"{"available": true, "system": {"disks": [
            {"role": "library-1", "used_gb": 78, "total_gb": 100}, {"role": "library-2", "used_gb": 1, "total_gb": 4}]},
            "gpu": [{"device": "/dev/dri/renderD128", "video_busy_pct": 40, "render_busy_pct": 5}, {"device": "x"}]}"#;
        of_resources(&mut a, &of(more));
        let lines = said(&a);
        assert!(
            lines.contains(&"storage_pct[Media] 78% graph".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"storage_pct[Media 2] 25% graph".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"gpu_pct[renderD128] 40% graph".to_owned()),
            "{lines:?}"
        );
        // What was measured long ago is not how it is.
        let mut a = Answer::default();
        of_resources(
            &mut a,
            &of(&more.replace("\"available\": true", "\"available\": true, \"stale\": true")),
        );
        assert!(a.values.is_empty());
    }

    #[test]
    fn the_rest_can_be_read() {
        let users: Users = recorded!("users");
        assert_eq!((users.items.len(), users.page.has_more), (1, false));
        let problems: Problems = recorded!("problems");
        assert_eq!(problems.totals.and_then(|t| t.problems), Some(0.0));
        let info: Info = recorded!("info");
        assert_eq!(
            (info.server_version.as_str(), info.api_major),
            ("d5b08d2b", Some(2))
        );
    }
}
