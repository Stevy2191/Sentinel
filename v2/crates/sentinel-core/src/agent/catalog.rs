//! The values that agents send, by name. Both sides use this list: the agent
//! to write them, the server to know what they are. A value that is not in it
//! is skipped, so an agent cannot fill the database with names of its own, and
//! a newer agent can send more than its server knows.
//!
//! What a network device has too is called the same (`cpu_pct`, `memory_pct`,
//! `storage_pct`), so levels of a folder and graphs work for both.

/// What a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metric {
    pub name: &'static str,
    /// `%`, `B`, `s`; empty for a word or a plain count.
    pub unit: &'static str,
    /// A word, and not a number.
    pub text: bool,
    /// There is one for each disk, card or core.
    pub many: bool,
    /// Each minute is kept for the graphs. The others are kept as they are now.
    pub graph: bool,
    /// The highest sample of a minute is kept as well, under this name.
    pub highest: Option<&'static str>,
}

const fn number(name: &'static str, unit: &'static str) -> Metric {
    Metric {
        name,
        unit,
        text: false,
        many: false,
        graph: false,
        highest: None,
    }
}

const fn graph(name: &'static str, unit: &'static str) -> Metric {
    Metric {
        graph: true,
        ..number(name, unit)
    }
}

const fn word(name: &'static str) -> Metric {
    Metric {
        text: true,
        ..number(name, "")
    }
}

const fn each(metric: Metric) -> Metric {
    Metric { many: true, ..metric }
}

/// CPU in use, of all cores together.
pub const CPU: Metric = Metric {
    highest: Some("cpu_pct_highest"),
    ..graph("cpu_pct", "%")
};
/// Waiting for a disk, while there was nothing else to do.
pub const CPU_IOWAIT: Metric = graph("cpu_iowait_pct", "%");
/// Wanted, but the hypervisor gave it to others.
pub const CPU_STEAL: Metric = graph("cpu_steal_pct", "%");
pub const CPU_CORE: Metric = each(number("cpu_core_pct", "%"));
/// Programs that run or wait to, on average over 1, 5 and 15 minutes.
pub const LOAD_1: Metric = number("load_1", "");
pub const LOAD_5: Metric = graph("load_5", "");
pub const LOAD_15: Metric = number("load_15", "");
/// Memory that programs could not get any more.
pub const MEMORY: Metric = graph("memory_pct", "%");
pub const MEMORY_USED: Metric = number("memory_used", "B");
pub const MEMORY_TOTAL: Metric = number("memory_total", "B");
pub const SWAP: Metric = graph("swap_pct", "%");
/// Of a file system: space in use, by its folder.
pub const STORAGE: Metric = each(graph("storage_pct", "%"));
pub const STORAGE_USED: Metric = each(number("storage_used", "B"));
pub const STORAGE_TOTAL: Metric = each(number("storage_total", "B"));
/// Places for files in use. Without one there can be no new file.
pub const INODES: Metric = each(graph("storage_inodes_pct", "%"));
pub const DISK_READ: Metric = each(graph("disk_read", "B/s"));
pub const DISK_WRITE: Metric = each(graph("disk_write", "B/s"));
/// Share of the time with something to do.
pub const DISK_BUSY: Metric = each(graph("disk_busy_pct", "%"));
/// How long one read or write takes, with its wait.
pub const DISK_DELAY: Metric = each(graph("disk_delay", "ms"));
/// Disks that work together, by the name of their array or ZFS pool:
/// `healthy`, `rebuilding`, `degraded` (one more that breaks may be the end) or
/// `failed`; some say more after a comma.
pub const RAID_STATE: Metric = each(word("raid_state"));
/// Whether the disks could be asked how they are (S.M.A.R.T.): `looked`, or
/// `failed` and why.
pub const DISKS_LOOKED: Metric = word("disks_looked");
/// What a disk said the last time: `healthy`, `hot`, `worn`, `bad sectors`,
/// `failing` or `unknown`, and after a comma what about it.
pub const DISK_HEALTH: Metric = each(word("disk_health"));
/// Since it said that.
pub const DISK_HEALTH_AGE: Metric = each(number("disk_health_age", "s"));
/// `awake`, `asleep` (it was not asked) or `no answer`, and why.
pub const DISK_POWER: Metric = each(word("disk_power"));
/// Its own verdict: `passed` or `failed`.
pub const DISK_VERDICT: Metric = each(word("disk_verdict"));
pub const DISK_MODEL: Metric = each(word("disk_model"));
pub const DISK_SERIAL: Metric = each(word("disk_serial"));
/// `hard disk`, `SSD` or `NVMe`.
pub const DISK_KIND: Metric = each(word("disk_kind"));
pub const DISK_SIZE: Metric = each(number("disk_size", "B"));
pub const DISK_TEMPERATURE: Metric = each(graph("disk_temperature", "C"));
/// Of what its maker promises for an SSD; it can be over 100.
pub const DISK_WEAR: Metric = each(graph("disk_wear_pct", "%"));
/// All the time that it ran.
pub const DISK_POWERED_ON: Metric = each(number("disk_powered_on", "s"));
/// Parts of a hard disk that it could not read, and those that it replaced.
pub const DISK_SECTORS_UNREAD: Metric = each(number("disk_sectors_unread", ""));
pub const DISK_SECTORS_REPLACED: Metric = each(number("disk_sectors_replaced", ""));
pub const NETWORK_IN: Metric = each(graph("network_in", "bps"));
pub const NETWORK_OUT: Metric = each(graph("network_out", "bps"));
pub const NETWORK_ERRORS: Metric = each(graph("network_errors", "/s"));
pub const NETWORK_DROPPED: Metric = each(graph("network_dropped", "/s"));
pub const UPTIME: Metric = number("uptime", "s");
pub const PROCESSES: Metric = graph("processes", "");
/// People, and not their sessions.
pub const SIGNED_IN: Metric = number("signed_in_users", "");
/// A service that starts by itself, or is in trouble: `running`, `starting`,
/// `restarting` (again and again), `stopped`, `ended` (by itself, as it may) or
/// `failed`, which may say why after a comma.
pub const SERVICE_STATE: Metric = each(word("service_state"));
/// Those that should run and do not, by name, or `none`.
pub const SERVICES_TROUBLE: Metric = word("services_trouble");
/// A container of Docker: `running`, `starting`, `unhealthy`, `restarting`,
/// `stopped` (and should run), `ended` (and may), `failed` or `paused`; some
/// say more after a comma.
pub const CONTAINER_STATE: Metric = each(word("container_state"));
/// Those that should run and do not, or are not well, by name; or `none`.
pub const CONTAINERS_TROUBLE: Metric = word("containers_trouble");
/// Of all cores together.
pub const CONTAINER_CPU: Metric = each(graph("container_cpu_pct", "%"));
pub const CONTAINER_MEMORY: Metric = each(graph("container_memory", "B"));
/// How often Docker started it again since it was made.
pub const CONTAINER_RESTARTS: Metric = each(number("container_restarts", ""));
/// What its own health check says: `healthy`, `unhealthy` or `starting`;
/// `none` without one, and when it does not run.
pub const CONTAINER_HEALTH: Metric = each(word("container_health"));
/// Since Docker started it the last time.
pub const CONTAINER_UPTIME: Metric = each(number("container_uptime", "s"));
/// `nginx:1.29`, as it was asked for.
pub const CONTAINER_IMAGE: Metric = each(word("container_image"));
/// Since that image was made; not there when it does not say.
pub const CONTAINER_IMAGE_AGE: Metric = each(number("container_image_age", "s"));
/// Ports of the host that lead to it, such as `8080:80, 127.0.0.1:53:53/udp`;
/// or `none`.
pub const CONTAINER_PORTS: Metric = each(word("container_ports"));
/// Its addresses in Docker's networks, or `none`.
pub const CONTAINER_ADDRESS: Metric = each(word("container_address"));
/// How much goes through it now. There are no graphs of these.
pub const CONTAINER_IN: Metric = each(number("container_in", "bps"));
pub const CONTAINER_OUT: Metric = each(number("container_out", "bps"));
pub const CONTAINER_READ: Metric = each(number("container_read", "B/s"));
pub const CONTAINER_WRITTEN: Metric = each(number("container_written", "B/s"));
/// A port on which a program waits, such as `443/tcp`: `open to the network`
/// or `this server only`, and after a comma the program, if it is known.
pub const LISTENING_PORT: Metric = each(word("listening_port"));
/// A file or folder that a person wants checked, by its path: `there`, `not
/// there`, `no access` or `no answer`; `there, not all of it` when it could
/// not look at everything. The others are only there with `there`.
pub const FILE_STATE: Metric = each(word("file_state"));
pub const FILE_COUNT: Metric = each(graph("file_count", ""));
/// All of them together.
pub const FILE_TOTAL: Metric = each(graph("file_total", "B"));
/// The one that was changed last: its name, how long ago, and how large.
pub const FILE_NEWEST: Metric = each(word("file_newest"));
pub const FILE_AGE: Metric = each(number("file_age", "s"));
pub const FILE_SIZE: Metric = each(graph("file_size", "B"));
/// A job that the system runs by a plan (a timer of systemd), by its name:
/// `worked`, `running`, `failed, exit code 3`, `not run yet` or `turned off`.
pub const JOB_STATE: Metric = each(word("job_state"));
/// Since it began the last time.
pub const JOB_AGE: Metric = each(number("job_age", "s"));
/// Programs with a name that a person wants checked, by that name: how many
/// run, and what they use together, of all cores.
pub const PROGRAM_COUNT: Metric = each(graph("program_count", ""));
pub const PROGRAM_CPU: Metric = each(graph("program_cpu_pct", "%"));
pub const PROGRAM_MEMORY: Metric = each(graph("program_memory", "B"));
/// A log file that a person wants searched, by its path: `there`, `there, not
/// all of it` when more was written than the agent reads, `not there`, `not
/// allowed`, `no access` or `no answer`.
pub const LOG_STATE: Metric = each(word("log_state"));
/// Lines with what somebody looks for, found at the last look.
pub const LOG_LINES: Metric = each(graph("log_lines", ""));
/// Since the last line that is a warning, and one that is critical; not there
/// when there was none.
pub const LOG_WARNING_AGE: Metric = each(number("log_warning_age", "s"));
pub const LOG_CRITICAL_AGE: Metric = each(number("log_critical_age", "s"));
/// Those lines, with the ones around them. They are for the check and are not
/// kept as values.
pub const LOG_WARNING_LINE: Metric = each(word("log_warning_line"));
pub const LOG_CRITICAL_LINE: Metric = each(word("log_critical_line"));
/// A check from a script on the host, by its name: `ok`, `warning`, `critical`
/// or `unknown`, and after a comma its text.
pub const SCRIPT_CHECK: Metric = each(word("script_check"));
/// Its numbers ([`super::scripts::write`]). The check keeps them.
pub const SCRIPT_NUMBERS: Metric = each(word("script_numbers"));
/// A script, by the name of its file: `worked, 2 checks`, or `failed` and why.
pub const SCRIPT_STATE: Metric = each(word("script_state"));
/// Updates of the operating system: `looked`, or `failed` and why.
pub const UPDATES_STATE: Metric = word("updates_state");
/// What the system would install.
pub const UPDATES_WAITING: Metric = number("updates_waiting", "");
/// Those that close a security hole. Not told by a system that does not say.
pub const UPDATES_SECURITY: Metric = number("updates_security", "");
/// How long the oldest of those has been known here.
pub const UPDATES_SECURITY_AGE: Metric = number("updates_security_age", "s");
/// Since the system itself last asked for new ones.
pub const UPDATES_LOOKED_AGE: Metric = number("updates_looked_age", "s");
/// Their names, those for security first.
pub const UPDATES_NAMES: Metric = word("updates_names");
/// `no`, or `yes` and what for.
pub const RESTART_NEEDED: Metric = word("restart_needed");
/// The programs that use the most, by name with a percentage, while that is
/// much. They explain a check and are not kept.
pub const TOP_CPU: Metric = word("top_cpu");
pub const TOP_MEMORY: Metric = word("top_memory");
/// What the agent uses itself, of one core.
pub const AGENT_CPU: Metric = graph("agent_cpu", "%");
pub const AGENT_MEMORY: Metric = graph("agent_memory", "B");
/// Reports that wait on the host's disk.
pub const AGENT_WAITING: Metric = graph("agent_waiting", "");
/// How far the host's clock is ahead of the server's. The server measures it.
pub const CLOCK_DIFFERENCE: Metric = graph("clock_difference", "s");

/// What an agent may put in a report. The others are filled in by the server.
const REPORTED: [Metric; 88] = [
    CPU,
    CPU_IOWAIT,
    CPU_STEAL,
    CPU_CORE,
    LOAD_1,
    LOAD_5,
    LOAD_15,
    MEMORY,
    MEMORY_USED,
    MEMORY_TOTAL,
    SWAP,
    STORAGE,
    STORAGE_USED,
    STORAGE_TOTAL,
    INODES,
    DISK_READ,
    DISK_WRITE,
    DISK_BUSY,
    DISK_DELAY,
    RAID_STATE,
    DISKS_LOOKED,
    DISK_HEALTH,
    DISK_HEALTH_AGE,
    DISK_POWER,
    DISK_VERDICT,
    DISK_MODEL,
    DISK_SERIAL,
    DISK_KIND,
    DISK_SIZE,
    DISK_TEMPERATURE,
    DISK_WEAR,
    DISK_POWERED_ON,
    DISK_SECTORS_UNREAD,
    DISK_SECTORS_REPLACED,
    NETWORK_IN,
    NETWORK_OUT,
    NETWORK_ERRORS,
    NETWORK_DROPPED,
    UPTIME,
    PROCESSES,
    SIGNED_IN,
    SERVICE_STATE,
    SERVICES_TROUBLE,
    CONTAINER_STATE,
    CONTAINERS_TROUBLE,
    CONTAINER_CPU,
    CONTAINER_MEMORY,
    CONTAINER_RESTARTS,
    CONTAINER_HEALTH,
    CONTAINER_UPTIME,
    CONTAINER_IMAGE,
    CONTAINER_IMAGE_AGE,
    CONTAINER_PORTS,
    CONTAINER_ADDRESS,
    CONTAINER_IN,
    CONTAINER_OUT,
    CONTAINER_READ,
    CONTAINER_WRITTEN,
    LISTENING_PORT,
    FILE_STATE,
    FILE_COUNT,
    FILE_TOTAL,
    FILE_NEWEST,
    FILE_AGE,
    FILE_SIZE,
    JOB_STATE,
    JOB_AGE,
    PROGRAM_COUNT,
    PROGRAM_CPU,
    PROGRAM_MEMORY,
    LOG_STATE,
    LOG_LINES,
    LOG_WARNING_AGE,
    LOG_CRITICAL_AGE,
    LOG_WARNING_LINE,
    LOG_CRITICAL_LINE,
    UPDATES_STATE,
    UPDATES_WAITING,
    UPDATES_SECURITY,
    UPDATES_SECURITY_AGE,
    UPDATES_LOOKED_AGE,
    UPDATES_NAMES,
    RESTART_NEEDED,
    SCRIPT_CHECK,
    SCRIPT_NUMBERS,
    SCRIPT_STATE,
    TOP_CPU,
    TOP_MEMORY,
];

/// The value with this name, if an agent may send it.
pub fn reported(name: &str) -> Option<Metric> {
    REPORTED.into_iter().find(|m| m.name == name)
}

/// The value that is kept under this name, whoever measured it.
pub fn kept(name: &str) -> Option<Metric> {
    let own = [AGENT_CPU, AGENT_MEMORY, AGENT_WAITING, CLOCK_DIFFERENCE];
    reported(name).or_else(|| own.into_iter().find(|m| m.name == name))
}
