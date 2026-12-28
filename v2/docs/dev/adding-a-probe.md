# Add a probe

A probe is a kind of check: ping, website, DNS. This walks through adding
one, using an **SSH greeting** check as the example. It connects to a port,
reads the line an SSH server sends first, and warns when that is slow. The
example is not part of Sentinel; the code here was compiled and run
against the real scheduler before it was written down.

Read [probes.md](probes.md) for the probes that exist, and
[architecture.md](architecture.md) for the path a result takes.

## Do you need one?

Often not. A TCP check with `expect` already answers "does something SSH-like
answer on port 22". Add a probe when the check needs its own protocol, its
own measured values or its own settings.

## The shape

A probe is split in two, and the split matters:

| Half | Where | Knows | Does not know |
| --- | --- | --- | --- |
| **Measure** | `crates/sentinel-probes/src/ssh.rs` | The protocol | Hosts, settings, states |
| **Judge** | `crates/sentinel-server/src/probes.rs` | The service's settings, what is OK | Sockets |

Measuring can then be tested against a local server and judging against
made-up reports, without waiting for a real device to misbehave.

## 1. Measure

New module, added to `lib.rs` as `pub mod ssh;`. It returns a report of
facts, or an error that says why there is none:

```rust
pub struct SshReport {
    /// The greeting as received (untrusted text).
    pub greeting: String,
    /// From starting to connect to the end of the greeting (ms).
    pub response_ms: f64,
}

pub async fn check(address: IpAddr, port: u16, timeout: Duration) -> Result<SshReport, SshError> {
    let connect = |e: std::io::Error| SshError::Connect { port, reason: e.to_string() };
    let started = Instant::now();
    let read = async {
        let stream = TcpStream::connect((address, port)).await.map_err(connect)?;
        let mut stream = stream.take(GREETING_LIMIT);
        let mut line = Vec::new();
        while !line.ends_with(b"\n") && stream.read_buf(&mut line).await.map_err(connect)? > 0 {}
        Ok(SshReport {
            greeting: String::from_utf8_lossy(&line).into_owned(),
            response_ms: millis(started.elapsed()),
        })
    };
    tokio::time::timeout(timeout, read).await.map_err(|_| SshError::Timeout(port))?
}
```

- **Limit everything you read** (`take` here). The other end may be broken
  or hostile.
- **Honor the timeout** for the whole check, not per step.
- Error text is shown to people: `Could not reach port 22: ...`.
- Test against a listener on `127.0.0.1:0`. Tests never use the internet.

## 2. Name the kind

The same word, `ssh`, goes in four places:

1. `ProbeKind` in `scheduler.rs`: the variant, `parse`, `as_str`, and
   `pool`, which picks the concurrency limit it shares (`Pool::Tcp` here).
   If the far end must not be asked often, set a floor in `min_timing`, as
   domain expiry does.
2. `ServiceKind` in `services.rs`: the variant and `as_str`. This is what
   the API accepts.
3. The CHECK on `services.kind`, in a new migration (use the next free
   number):

   ```sql
   ALTER TABLE services DROP CONSTRAINT services_kind_check;
   ALTER TABLE services ADD CONSTRAINT services_kind_check
       CHECK (kind IS NOT NULL AND kind IN ('icmp', 'tcp', 'http', 'tls', 'dns', 'domain', 'push', 'ssh'));
   ```

   Start from the list as the newest migration left it. If a test still
   says `violates check constraint`, cargo has not noticed the new file:
   `touch crates/sentinel-store/src/lib.rs`.
4. The test `kinds_and_pools` in `scheduler.rs`.

The compiler finds the places in 1 and 2 that you miss, except
`ProbeKind::parse`. That one and the migration fail only in tests.

## 3. Read the settings

`services.params` is JSON from a person, so parse it into a struct and
collect every error by field, not only the first:

```rust
impl SshParams {
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(params, &["port", "warn_ms"], &mut e);
        let p = Self {
            port: u16::try_from(int(params, "port", 1, 65_535, 22, &mut e)).unwrap_or(22),
            warn_ms: int(params, "warn_ms", 1, 60_000, 1_000, &mut e),
        };
        if e.is_empty() { Ok(p) } else { Err(e) }
    }
}
```

- `{}` should work wherever a sensible default exists.
- Unknown keys are errors, so a typo is not silently ignored.
- Add the kind to `check_params`; the service API then rejects bad
  settings with a message per field.
- **Never put a secret in `params`**: it is stored and returned as it is.
  Sealed secrets are described under "Secrets" in
  [services.md](services.md).

## 4. Judge the report

```rust
pub fn judge(&self, r: &SshReport) -> ProbeOutput {
    let greeting = tcp::printable(r.greeting.as_bytes(), 200);
    let said = format!("\"{greeting}\" in {} ms", short(r.response_ms));
    let slow = r.response_ms >= self.warn_ms as f64;
    let (state, text) = if !greeting.starts_with("SSH-") {
        (ServiceState::Critical, format!("Port {} is not SSH, it said {said}", self.port))
    } else if slow {
        (ServiceState::Warning, format!("{said} (limit {} ms)", self.warn_ms))
    } else {
        (ServiceState::Ok, said)
    };
    ProbeOutput {
        state,
        output: format!("{}: {text}.", word(state)),
        values: vec![named("response_time", ms(r.response_ms))],
    }
}
```

**Pick the state by what Sentinel knows:**

| State | When |
| --- | --- |
| OK | It works |
| WARNING | It works, but look soon: slow, expiring, partly wrong |
| CRITICAL | It does not work: refused, timed out, wrong answer |
| UNKNOWN | Sentinel could not tell: bad settings, no permission, a third party did not answer |

Judge one result only. Repeats, flapping and when to open a problem are the
state engine's job, so do not count failures in a probe.

**Output** is one plain sentence, `STATE: what happened.`, with the limit
when one was crossed. Everything the device sent goes through
`tcp::printable`: it removes control characters and caps the length.

**Values** become graphs. Names are lower snake case (`a-z`, `0-9`, `_`,
`.`, at most 100 characters; the database checks), with the unit in `unit`,
not in the name. Do not rename one later: the name is part of the series'
identity, so its history would stay behind under the old name. Send a value
only when it was measured, never a zero in its place.

## 5. Connect the two

```rust
impl Probe for Ssh {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let spec = spec.clone();
        Box::pin(async move {
            let params = match SshParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(target) = spec.target.as_deref() else {
                return unknown("The host has no address or DNS name to connect to.");
            };
            // Finish before the scheduler gives up, to say why ourselves.
            let limit = timeout.saturating_sub(Duration::from_millis(200));
            let lookup = Duration::from_secs(5).min(limit / 2);
            let address = match sentinel_probes::resolve(target, lookup).await {
                Ok(a) => a,
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            match ssh::check(address, params.port, limit.saturating_sub(lookup)).await {
                Ok(r) => params.judge(&r),
                Err(e) => ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            }
        })
    }
}
```

Register it in `probes::all()`:

```rust
.register(ProbeKind::Ssh, Arc::new(Ssh))
```

- `run` always returns an output. There is no error path: a failure is a
  state with a reason.
- `timeout` is the check interval, at most 60 seconds. Past it the
  scheduler drops the future and reports "The check did not finish", which
  tells people less than your own message would.
- One probe object serves every check of its kind, many at a time. Keep
  shared clients in it (as `Http` does), never per-check state.

## 6. Test

| Test | Where |
| --- | --- |
| The measurement, against a local server, including silence and refusal | `sentinel-probes/src/ssh.rs` |
| `parse`: defaults, each bad field, unknown keys | `probes.rs` |
| `judge`: each state, exact output text, value names | `probes.rs` |
| End to end: a service in a test database, run by the real scheduler | `crates/sentinel-server/tests/scheduler.rs`; copy `the_real_tcp_probe_checks_a_local_port` |

```
cargo test --locked -p sentinel-probes ssh
cargo test --locked -p sentinel-server --lib probes::
./scripts/test-db.sh -p sentinel-server --test scheduler
```

Then the full checks from `v2/CLAUDE.md`. A new crate must also pass
`cargo deny --locked check` and `cargo audit` (CI's `deps` job).

## 7. Document

- The article listed in `v2/help/index.json` under **Checks**, or the web
  build fails.
- A Help article in `v2/help/` for the check: what it does, each setting
  with its default, example output, what to do when it fails.
- A section in [probes.md](probes.md) for what the next developer would
  not guess: library quirks, choices you made and why.

## Checklist

- [ ] Module in `sentinel-probes`, with limits and a timeout
- [ ] `ProbeKind`: variant, `parse`, `as_str`, `pool`, `min_timing` if needed
- [ ] `ServiceKind`: variant, `as_str`
- [ ] Migration for the `services.kind` CHECK
- [ ] `XxxParams` with `parse` and `judge`; the kind in `check_params`
- [ ] `impl Probe`, registered in `probes::all()`
- [ ] Tests at all four levels
- [ ] Help article, and a section in `probes.md`
