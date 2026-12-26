# Outside services (developer notes, P4-F9)

"Is it them or us?" Help: [outside services](../../help/outside-services.md).

| Part | Where |
| --- | --- |
| Which hosts are outside services | `outside_services` (migration 0154), one row for a host |
| Reading a status feed | `outside::feed` (no network, no database) |
| The check of kind `vendor`, finding a feed | `outside::check` |
| The verdict | `outside::verdict` |
| The line of 24 hours | `outside::day` |
| The built-in list | `outside::known` |
| Database, answers | `store::outside`, `api::outside` |
| Page | `web/src/pages/OutsideServices.tsx`, `web/src/outside/` |

Tests: `tests/outside.rs`, `web/e2e/outside*.spec.ts`, and those beside the code.

## A service is a host

An outside service is a host without a check of its own, with services: `http` for a web
page, `latency` for an address, `vendor` for the status feed. So problems, alerts,
downtimes, history, permissions and "check now" are those of every host. The table only
holds what a host has no place for: what depends on it, and the page for people.

## Reading a feed

`feed::read` tells the kinds apart by what is in them, not by the address:

| Feed | What is read |
| --- | --- |
| Statuspage (`/api/v2/summary.json`) and Webex (`/index.json`) | The whole, each part (with its group before its name), open incidents |
| Slack (`/api/v2.0.0/current`) | Whether something is open, and what |
| RSS or Atom with a state in each title ("Desk - Operational") or a `<status>` | Each part |
| Any other RSS or Atom | Notices. Open: changed in the last 24 hours, and neither title nor text says that it is over or planned |

Everything in a feed is untrusted: text becomes one line of 200 characters at most, the
answer is cut at 1 MB, and XML with a DTD is refused (`roxmltree`), so entities cannot
grow. A state that Sentinel does not know is `UNKNOWN`, never OK.

A chosen part that is gone from the feed gives `UNKNOWN` too: the vendor renamed it, and a
person has to choose again.

`check::look` tries the link itself, then the usual places on the same host, then what
the page names in its head. Only a person who may change hosts can make the server do that,
and the answer has only what was read from a feed: the same people can add a website check
to any address.

Not tried against the real feeds from the build machines, which cannot reach them; the
shapes come from the vendors' documents and from reading the feeds by hand.

## The verdict

`verdict()` uses confirmed states only. A service whose vendor reports trouble is left
out when the others are counted: that it fails says nothing about this side. It looks at
all outside services, also at those that the caller may not see; the answer gives away
only how many of them fail.

"Likely outside" on a problem is worked out in the browser from `GET /outside`: it shows
as long as the verdict is `them`.

## Later

- Microsoft 365: the service health of the tenant, over Graph
  (`ServiceHealth.Read.All`).
- Checks from other sites, with the agent (phase 5), and a line for the status page.
