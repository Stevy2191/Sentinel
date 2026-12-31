# AI assistants (MCP server)

Sentinel speaks the [Model Context Protocol](https://modelcontextprotocol.io),
so that Claude or any other MCP app can look, test and propose changes.
User-facing: `v2/help/ai-assistants.md`.

Code in `crates/sentinel-server/src/`: `api/mcp.rs` (the protocol),
`assistants/` (everything an assistant can do), `api/assistants.rs` (what the
page asks). The rest: `crates/sentinel-store/src/assistants.rs`,
`migrations/0195_assistants.sql` and `0196_assistant_sign_in.sql`, `web/src/pages/Assistants.tsx`,
`web/src/assistants/`. Tests: `tests/assistants.rs`,
`web/e2e/assistants.changes.spec.ts`.

## The connection

`POST /mcp`, answers in JSON, no sessions and no streams: each request stands
alone, so a proxy has nothing to buffer and a restart breaks nothing. Both the
2026-07-28 protocol and the older ones that begin with `initialize` work.

- Only `Authorization: Bearer`. A cookie never counts, so no page of another
  site can use it.
- Only the key of an assistant (`sntlai_...`, table `assistants`, SHA-256 kept).
  API tokens are refused here, and a key opens nothing but `/mcp`.
- 404 while `assistants.enabled` is off (the default), 401 for one that is shut
  out, 120 requests a minute for each assistant.

## Whose account

Nobody's (owner, 2026-12-30): an assistant must not sign in as a person, so that
shutting it out touches nobody else. `assistants/access.rs` adds, changes and
removes them; only administrators in a browser get there. Name, on or shut out,
and whether it may propose are read again for each request, so a change counts
at once. Shutting one out also refuses what it has waiting, and a proposal that
was on its way is refused by the lock in `store::lock_waiting`.

Inside, it is a `Caller` with `Via::Assistant`, `Access::assistant()` (every
site, not an administrator, nothing of configurations, media servers, people and
credentials) and a stand-in user with id 0. **A handler that saves
`caller.user.id` has to save none for id 0**, as `api/net_tools.rs` does. In the
audit log it is an actor of its own kind, `assistant`.

One that only looks gets the class `Look` and nothing else.

## Apps that sign in

Claude on the web and on the phone, and ChatGPT, take no key: they do OAuth 2.1
(`api/oauth.rs`, `assistants/sign_in.rs`, page `ConnectAssistant.tsx`, tables
`assistant_codes` and `assistant_tokens`). The 401 of `/mcp` says where to
start. The app gets an assistant of its own (`key_hash` is null), not the
account of the administrator who says yes.

- **Registering saves nothing.** The id of an app is what it said about itself
  with our signature, so strangers cannot fill the database. An id that is an
  address (client ID metadata document) is not opened, since a stranger could
  then make Sentinel open any address; it only counts for the host that it
  names.
- **A code goes only** to the exact addresses of Claude and ChatGPT
  (`sign_in::Goes`), or to a program on the person's own computer. A new app
  needs a line there.
- A code works once, for 5 minutes, with PKCE. A token to ask with works for an
  hour, one to refresh for 90 days and once. If it comes back later than a
  minute after that, all tokens of the assistant are removed.
- Shut out counts for tokens as for keys: `store::find` looks at `enabled` each
  time.
- `assistants.address` is for a second host name that publishes only these
  paths. Addresses in the answers come from the settings, never from the
  request.

## The tools are the API

There are 12 tools, not one for each endpoint: `read`, `run_test` and
`propose_changes` take a method, a path and a body, and
`find_operations` and `describe_operation` show what there is. Both come from
our own OpenAPI description (`assistants/spec.rs`), and requests go through the
router like any other (`assistants/dispatch.rs`), so permissions, sites, checks
and "every change waits for review" hold without a second copy.

A text that is longer than one answer (60,000 bytes), such as the configuration of a firewall,
comes in parts: `read` takes `from_line`, and `find` for only the sections with
some words. Both work on what the API answered, so secrets are hidden already.

**A new endpoint has to be put in a class** in `assistants/catalog.rs`; a test
fails until it is. When in doubt: `Explain`.

| Class | |
| --- | --- |
| `Look` | Reads. By itself |
| `Test` | Asks a device something now, changes nothing. By itself; a DNS name that Sentinel does not know, or an IPv6 address of the internet, is refused, since asking can carry data out |
| `Change` | Waits for a yes (a step with characters that cannot be seen is refused), small things such as a comment too. There is no setting that lets any of them go |
| `Explain` | Refused: deleting, people, sign-ins, secrets, backups, server settings, who watches what |

`assistants/instructions.md` is what an assistant is told on connecting,
`assistants/checks.md` describes the settings of each check, which OpenAPI does
not know (a test compares it with the code). `assistants/everyday.md` has what
people do every day in the words of the pages, such as the switch *Monitor* of a
system service, with the operation behind it: the API says "offer", and an
assistant that searched for "monitor" said that it could not be done. **A new
switch or button on a page belongs there**; tests compare it with the API and
search for the usual words. `build.rs` puts the Help articles
into the server for `search_help` and `read_help`.

## Proposals

`assistants/proposals.rs`. A plan of up to 40 steps is checked before it is
kept, so the assistant hears about mistakes and not the person:

- The body fits the API's description, and has no secret or personal sign-in in
  it.
- A `PUT` replaces everything. Fields that the assistant did not mention are
  filled in from what is there now. What cannot be is shown to the person as
  "May be emptied". When the step runs, they are filled in again, because an
  earlier step of the plan may have changed them.
- Which host is behind which (`PUT /hosts/{id}/relatives`): `links.rs` follows
  the links through the plan, and the page lists each one that a step takes
  away. A step that would take away another one when it runs stops.
- What a host reports (`/devices/offers`, `/hosts/{id}/offers`) has to be there:
  the API skips what is not, and the person would say yes to nothing.
- What the person reads (what a step does, the names, before and after) comes
  from Sentinel. Only the title and the reason are the assistant's.

`{step1.id}` stands for the id that step 1 made.

A yes is `POST /assistants/proposals/{id}/approve`, by an
administrator with a browser session. The steps then run as that person, in order, and stop at the first that
fails. If a field that a step changes is no longer what it was, nothing runs
(409). Plans are sealed in the database, dropped after 7 days without an
answer, and forgotten a year later.

An assistant can take back its own plan while it waits (`withdraw_proposal`). The plan
counts as rejected, and the audit log has `assistant.withdraw`.

Some steps are proposed for their answer, such as `POST /devices/detect`: does
the device accept the credential? For those in `proposals::ANSWERS`, the answer is kept in
the outcome, without secrets, and `check_proposal` shows it. The step runs as the
person who said yes, who may see more than an assistant, so do not put an
operation there that answers with people, media servers or a new key.

## Audit log

`assistant.read`, `.test`, `.refused` and `.propose` by the assistant;
`.approve`, `.reject`, `.add`, `.change`, `.shut_out`, `.let_in`, `.new_key`,
`.connect` and `.remove` by the administrator, and `.signed_out` by Sentinel. The changes themselves are there as
always, by the person.
