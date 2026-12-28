# Push checks (developer notes, D8)

| Piece | Where |
| --- | --- |
| Token, settings, ping parsing, output, rate limits | `crates/sentinel-server/src/push.rs` |
| Ping endpoint `GET`/`POST /api/v2/push/{token}` | `crates/sentinel-server/src/api/push.rs` |
| Token made on create, replaced by `POST /services/{id}/push-token` | `crate::services` (`make_push_token`, `new_push_token`) |
| Columns `push_token_hash`, `push_last_at` | migration `0022_push_checks.sql`; queries in `sentinel_store::services` |
| Late pings | `Judge::sweep_stale` in `ingest.rs` (`push_late`) |
| Tests | `push.rs` unit tests, `tests/push.rs`, `tests/ingest.rs` |

**Tokens.** `sntp_` + 43 base64url characters (256 random bits from
`getrandom`). Only SHA-256 is stored (a unique partial index finds the
service). A plain hash is enough because the token is random, unlike a
password. `token_hash` refuses anything not shaped like a token, so junk
never reaches the database. The token appears once, in the create answer
(`push.token`, `push.path`) or the replace answer; `ServiceView` never has
it on read, and `record` drops `push` from the change history.

**Pings.** No session and no CSRF concern (no cookie is used); the CSRF
layer still requires a JSON content type when there is a body. Fields come
from the JSON body, then the query string (query wins). Unknown fields are
ignored. `read_ping` maps `status` words and Nagios exit codes; the message
goes through `tcp::printable` (untrusted). The handler updates
`push_last_at`, then submits a `CheckResult` with `passive: true`: `Judge`
uses `max_attempts = 1` for those, so a ping's state is HARD at once. A
full ingest queue answers 503 so the sender retries.

**Rate limits** (in memory, per server, fixed one-minute windows in
`PushIntake`): 30 pings a minute per service, and 20 unknown tokens a
minute per client address (the address comes from `ClientInfo`, so only
trusted proxies' `X-Forwarded-For` counts). A blocked address gets 429
even for a real token until the window ends.

**Late.** `sweep_stale` (every minute) loads the enabled services with
`services::sweep`. For a push service that has had a ping, the deadline is
`max(push_last_at, status.last_check) + period + grace`; past it a
CRITICAL input (HARD, `based_on` the last check so a ping in between
wins) says how long it has been quiet. Because the verdict moves
`last_check`, the next one comes a whole period plus grace later. A push
service that never had a ping stays PENDING.

**Not yet:** a "start" ping to time a job's run, and thresholds on the
value (trigger expressions, D9).
