# Find a device (developer notes, P4-F1)

**Tools > Find a device** and **Find … on the network** in the search. It reads
what [what is connected to what](connections.md) keeps and writes nothing.

| Part | Where |
| --- | --- |
| What was typed | `connections::asked` (no database) |
| Search in the tables | `store::find` |
| History and the way to it | `connections::been` (no database) |
| Answers | `api::find`: `GET /find?q=`, `POST /find/list`, `GET /find/{mac}` |
| Page | `web/src/pages/FindDevice.tsx`, `web/src/find/` |

Tests: `tests/find.rs`, `web/e2e/find.spec.ts`, and those beside the code.

## Reading the question

Nobody says what kind of thing they typed, so one text can be several questions
(`asked::read`). Each has a pattern for `LIKE` and a rank, and the best rank of a
device decides its place. `cafe` is part of a MAC address and of a name.

- A whole address or a whole MAC address is only that.
- 4 to 11 hexadecimal digits are the end of a MAC address first, then the start.
- `%`, `_` and `\` of the reader have no meaning for `LIKE`.
- In a list only whole names count. A part of a name would give a wrong device
  without anyone noticing. The end of a MAC address is allowed, and the answer
  says how many others fit.

Makers are looked up in the list in the program (`connections::maker`), and their
MAC prefixes go into the same query.

## Who sees what

A station has no folder. A caller finds it when a host in one of their folders
has it in its MAC or ARP table; otherwise it is as if it did not exist (404). For
those found, place, history and the way are worked out from all switches, because
otherwise an uplink of their own switch would look like the port. A switch they
may not see is left out of the answer: a place without `on` and `port`, which the
page calls "A device you cannot see".

## Where it has been

All switches on the way to a station have it in their tables, so it has many stays
at once. `been::been` cuts the time at every start and end, and in each piece the
closest port counts, by the same order as `place::place`. Pieces on the same port
become one. Switches are not read at the same moment: a short piece on an uplink
beside another one is that, and is left out.

What a port led to in the past is not kept. How many other stations it had on that
day is (`store::stations_then`), and tells an uplink from a port with one device.

## The way to it

`been::way` goes from the farthest device that has the station in its tables to its
port, along the links of B2. A link counts only when it is on the very port
where the switch has the station (or the router has its address), so it is the way
that packets take and not only one that exists. Steps over a link
that Sentinel worked out say so (`worked_out`).

## Size

With 20,000 stations in the tables one search takes about 0.1 s and a list of
500 lines 0.04 s on a developer's machine. An answer has at most 200 devices
(`more` says that there are others).

## Not here yet

- Who is signed in on it (phase 7) and port actions (phase 8).
- The wall jack (F2).
