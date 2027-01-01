# Media servers

Sentinel asks a media server how it is, as it asks a switch over SNMP: one round of
requests answers all its checks (plan: `v2/docs/plans/later-media-and-game-servers.md`,
L2 and L3). Silo is the first. Nothing is installed on it, and Sentinel only reads.

| Where | What |
| --- | --- |
| `crates/sentinel-media` | Asks. One file for each media server (`silo.rs`); `http.rs` has the limits. No database |
| `crates/sentinel-media/recorded` | What a real server said, without private data |
| `crates/sentinel-profiles/profiles/silo.yaml` | What is worth watching, and the levels |
| `sentinel-server/src/media/mod.rs` | `MediaCollector`: one round, and what is kept |
| `sentinel-server/src/media/checks.rs` | From values to offers and states |
| `sentinel-server/src/api/media.rs` | `POST /api/v2/media/test`, before one is added |
| `web/src/pages/AddMedia.tsx`, `web/src/media/` | Add a media server. `APPS` lists those that can be added |
| `web/src/media/MediaOverview.tsx` | The host's page: `GET /api/v2/hosts/{id}/media` for the server and its disks, `GET /api/v2/hosts/{id}/values` for the rest. Each part shows only when its values are there |

## Checks

All are services of the kind `media`:

- `{"part": "answers", "app": "silo", "url": "https://…", "tls_verify": true}`: whether it
  answers. It has the key as the sealed secret `token`. One for each host.
- `{"part": "health", "metric": "media_errors", "instance": ""}`: one value, with levels of
  its own if a person set them. These depend on the first by themselves (view
  `service_links`), so a quiet media server is one problem.

A host with the first one is called "Media server" in lists, unless it has a Role tag or an
agent (`tags::kinds`).

In the schedule there is one entry, that of the first check, with the others in
`CheckSpec::device`. How often it is asked follows the rules for the kind `media`, at
least 30 seconds apart. Libraries, users and playback problems are asked every 10 minutes.

The key belongs to its server: scheme, name and port. Whoever changes one of these has to
enter the key again, or else it could be sent to a server of their own.

## Values

Every media server uses the same names, so that pages and rules need not know which one
it is. What one does not report is left out.

| Metric | Instance | What |
| --- | --- | --- |
| `media_version` | | Word |
| `media_uptime` | | Seconds |
| `media_restart_needed` | | `yes`, `no` |
| `media_parts_down` | | `none`, or the names of what stopped |
| `media_part_state`, `media_part_ms` | PostgreSQL, Redis | `running`, `stopped`; answer time |
| `media_errors`, `media_warnings` | | In 24 hours |
| `media_cpu_pct`, `media_load_1`, `media_gpu_pct` | | |
| `media_memory_pct`, `_used`, `_total` | | |
| `media_storage_pct`, `_used`, `_total` | Media, Converting | |
| `media_streams`, `media_converted` | | Now, and how many of them are converted |
| `media_bandwidth`, `_5m` | | Bits per second sent, over the last whole minute; average of the last five |
| `media_node_state`, `media_node_jobs` | Node | `running`, `stopped`, `being emptied`, `off` |
| `media_titles`, `media_added` | Library | Titles, and new ones in 30 days |
| `media_users` | | |
| `media_playback_problems`, `_month` | | Today and yesterday; 30 days |

## When something does not come

- The first question decides whether it answers. Refused keys and missing permissions are
  told in words (`media::refusal`).
- A field or a page that is gone is "not reported" and never an error for the whole
  server: Silo changes fast.
- When another part fails, its checks are Unknown for this round, and nothing is
  called new or gone. Something is gone when it is missing again and again.

## Safety

- `http://` only for private addresses. An address in the URL is checked when it is
  saved, a name each time it is looked up (`Nearby`), so that a key never crosses the
  internet in the open.
- No redirects and no proxy: the key goes to one server. Answers are cut at 4 MiB, and a
  question at 10 seconds.
- Names from the media server are text from outside: `clean` limits their length and
  takes control characters out.
- `Answer::streams` has who is watching what. It is not kept, not in results and not in
  alerts. `GET /api/v2/hosts/{id}/media/watching` and `…/watched` take `media.view` on that
  host, ask the media server at that moment (8 questions at once for all, others wait) and
  pass it on. Of the API tokens only `admin` ones keep that
  permission.

## Adding another

1. A file next to `silo.rs` with `now`, `seldom` and `about`, a word in `App`, and
   recorded answers with tests. Use the metrics above.
2. A profile with `match: [{ media: word }]` and checks with `media: true`.
3. In `media::refusal`, what to do when its key may not read.
4. In `web/src/media/media.ts`: `APPS`, with where its key is made and where its log is.
5. Its part of the Help article.

Tests: `cargo test -p sentinel-media`, and `crates/sentinel-server/tests/media.rs` with a
small server that says what the recorded one said.
