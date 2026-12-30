# Outside services (developer notes, P4-F9 and F10)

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
| The way there, over time | `outside::route`, `store::outside_routes`, `api::outside_routes` (migration 0155) |
| Page | `web/src/pages/OutsideServices.tsx`, `web/src/outside/` |

Tests: `tests/outside.rs`, `web/e2e/outside*.spec.ts`, and those beside the code.

## A service is a host

An outside service is a host without a check of its own, with services: `http` for a web
page, `latency` for an address, `vendor` for the status feed. So problems, alerts,
downtimes, history, permissions and "check now" are those of every host. The table only
holds what a host has no place for: what depends on it, and the page for people.

People want them apart from their own equipment, so these leave them out: the pages Hosts
and Services (`outside=false` on `GET /status/hosts` and `/status/services`), the totals
and availability of the Overview (`outside` in its answer has them), the board, and the
number of hosts of a folder. Without `outside`, the lists have both: the fields where a
person picks a host use that, and a host's own page too. A new list or count of hosts has
to choose; `status::OUTSIDE` is the condition. System health counts everything, as that is
about load.

## What counts as an answer

A vendor's web page often refuses a program: Outlook answers Sentinel with 417, Webex with
403. That is still an answer, so the web checks added on this page get
`ANSWERS` (`api::outside`) as `status_codes`. A person can change it on the host.
Sentinel says who it is and does not pretend to be a browser. Migration 0156 gave the same to
checks from the built-in list that nobody had changed.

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

Webex marks its groups with `isGroup` and gives them a state. They are its products, so they
can be chosen as well, and stand for every part in them. Choices made before Sentinel read
the groups hold a part's name alone; `chosen()` then takes the parts with that name in any
group.

The feed of Webex covers Commercial and Government: each product has `commercial` and
`fedRAMP`, its parts do not. `narrowed()` leaves out the other `edition`. A part has one
state for the whole world (`regionStatusMap` is always null); only incidents and maintenance
have `regions`, and the ids of what they touch. So with `regions` set, a part is taken for
fine when every open notice about it names other regions, and counts when none explains it.
The feed's "Webex Teams" is "Webex App" on the page, so Sentinel says that too.

A chosen part that is gone from the feed gives `UNKNOWN` too: the vendor renamed it, and a
person has to choose again. **Edit** still lists it (`notListed()` in `outside.ts`, which
follows `chosen()`), so that it can be taken away.

**Edit** reads the feed anew and saves the choices as the settings of the vendor check, over
`PUT /services/{id}`, before the notes. So the rules for them, the audit log and earlier versions
are those of any service. Untouched, the check is not sent.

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

The verdict beside a problem (`OutsideVerdict`) comes from `GET /outside`.

## Their problems

`api::outside::elsewhere()` gives the hosts whose problems are somebody else's: all outside
services but those with the verdict `us`. `GET /problems` works that out anew each time, from
the states alone (`store::outside::states`). It sets `outside` on a problem, counts them per
severity in `outside` of the page, filters with `outside=`, and puts them last with
`own_first=true`. So a problem moves to "On our side" when it starts to look like us, and
back; nothing is stored. The red counts are `severities` less `outside`. History is one list
by time.

## The route

`route::spawn` looks every minute for services that were not tried for 10 minutes, and
runs the MTR of the network tools (`tools::run`, 10 rounds over ICMP) for at most 4 at
once. It is not a check: it has no state, makes no problems and waits for nobody. A row of
`outside_routes` keeps the numbers of each step, not each packet; `retention::apply`
removes rows after 30 days. What went wrong is in `outside_services.route_error`.

- `changes()`: a router is new at its step when it was not seen there for 24 hours, so
  ways with several equal routers do not change all day. The answer reads one more day
  before the span for that.
- `real_loss()`: loss that at least half goes on at every later step, and only when the end
  answers.
- When the end never answers in the span, the points are those of the last router that
  does, and `lost` is null: nobody can tell. When it answers at other times, a route
  without it counts as 100% lost.
- At most 300 points: where one stands for several routes, it is the worst of them.

## Later

- Microsoft 365: the service health of the tenant, over Graph
  (`ServiceHealth.Read.All`).
- Checks from other sites, with the agent (phase 5), and a line for the status page.
