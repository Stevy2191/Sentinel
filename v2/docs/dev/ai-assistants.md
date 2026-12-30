# AI assistants (MCP server)

Sentinel speaks the [Model Context Protocol](https://modelcontextprotocol.io),
so that Claude or any other MCP app can look, test and propose changes.
User-facing: `v2/help/ai-assistants.md`.

Code in `crates/sentinel-server/src/`: `api/mcp.rs` (the protocol),
`assistants/` (everything an assistant can do), `api/assistants.rs` (what the
page asks). The rest: `crates/sentinel-store/src/assistants.rs`,
`migrations/0195_assistant_proposals.sql`, `web/src/pages/Assistants.tsx`,
`web/src/assistants/`. Tests: `tests/assistants.rs`,
`web/e2e/assistants.changes.spec.ts`.

## The connection

`POST /mcp`, answers in JSON, no sessions and no streams: each request stands
alone, so a proxy has nothing to buffer and a restart breaks nothing. Both the
2026-07-28 protocol and the older ones that begin with `initialize` work.

- Only `Authorization: Bearer`. A cookie never counts, so no page of another
  site can use it.
- Only tokens with scope `assistant` or `read`. `write` and `admin` are
  refused: with one of those in its settings, an app could call the rest of the
  API and go around the yes. An `assistant` token opens nothing but `/mcp`.
- 404 while `assistants.enabled` is off (the default), 120 requests a minute
  for each person.

## The tools are the API

There are 11 tools, not one for each endpoint: `read`, `run_test` and
`propose_changes` take a method, a path and a body, and
`find_operations` and `describe_operation` show what there is. Both come from
our own OpenAPI description (`assistants/spec.rs`), and requests go through the
router like any other (`assistants/dispatch.rs`), so permissions, sites, checks
and "every change waits for review" hold without a second copy.

**A new endpoint has to be put in a class** in `assistants/catalog.rs`; a test
fails until it is. When in doubt: `Explain`.

| Class | |
| --- | --- |
| `Look` | Reads. By itself |
| `Test` | Asks a device something now, changes nothing. By itself; a DNS name that Sentinel does not know is refused, since a lookup can carry data out |
| `Small` | Acknowledge, comment, check now. By itself if `assistants.small_actions` is `allow` |
| `Change` | Waits for a yes |
| `Explain` | Refused: deleting, people, sign-ins, secrets, backups, server settings, who watches what |

The assistant acts with `Access::for_assistant()`: its owner's, without
administrator and without reading configurations, media servers, people and
credentials.

`assistants/instructions.md` is what an assistant is told on connecting,
`assistants/checks.md` describes the settings of each check, which OpenAPI does
not know (a test compares it with the code). `build.rs` puts the Help articles
into the server for `search_help` and `read_help`.

## Proposals

`assistants/proposals.rs`. A plan of up to 40 steps is checked before it is
kept, so the assistant hears about mistakes and not the person:

- The body fits the API's description, and has no secret or personal sign-in in
  it.
- A `PUT` replaces everything. Fields that the assistant did not mention are
  filled in from what is there now. What cannot be is shown to the person as
  "May be emptied".
- What the person reads (what a step does, the names, before and after) comes
  from Sentinel. Only the title and the reason are the assistant's.

`{step1.id}` stands for the id that step 1 made.

A yes is `POST /assistants/proposals/{id}/approve`, with a browser session
only. The steps then run as that person, in order, and stop at the first that
fails. If a field that a step changes is no longer what it was, nothing runs
(409). Plans are sealed in the database, dropped after 7 days without an
answer, and forgotten a year later.

## Audit log

`assistant.read`, `.test`, `.refused`, `.propose`, `.act`, `.approve` and
`.reject`, with the name of the token. The changes themselves are there as
always, by the person.

## Not here yet

Signing in from claude.ai and the phone apps, which use OAuth and not a token.
