# MIB library (developer notes, P3-G1)

SNMP gives numbers. A MIB file says what they are called, their unit, what `2`
means and which values make up a table. Sentinel's own checks do not need any:
profiles know numbers ([device-profiles.md](device-profiles.md)). MIBs are for
making checks of values that no profile knows, and for showing answers with names.

Code: `crates/sentinel-mibs` (no I/O, wraps `mib-rs`),
`sentinel-server/src/mibs.rs` (the one in memory), `api/mibs.rs`, table
`mib_files`.

## What is in it

- **What ships:** the IETF and IANA modules in `crates/sentinel-mibs/ietf` and the
  language itself, which is part of the parser. MIB files of vendors never go into
  the repository: they are the vendor's.
- **What people add:** `.mib`, `.my` or `.txt` files, or zips of them. A file may have
  several modules, but no module is in two files. The same modules again take the
  place of the file. One that has the name of a module that ships is not used.
- **Permissive:** vendors write carelessly. What can be understood is used; the
  rest is listed with its line (`problems`).
- **`missing`** names the modules that a file needs and that are not there. Values
  below something in one of them have no number until it is added.

## In memory

The library is read when someone asks for it, for all users together, and let go
ten minutes after its last use. It takes about ten times as much memory as the
files. `mib_files::stamp` tells whether it is old, so no change has to announce
itself. Reading happens one at a time in a thread of its own.

## Untrusted files

Adding files needs `settings.manage`, and a bad file must not stop the server
anyway:

| Danger | What stops it |
| --- | --- |
| Large files, zips that unpack to gigabytes | 4 MB per file, 500 files and 32 MB per upload, 2,000 files and 32 MB in all. Sizes are counted while unpacking; what a zip claims is not believed. A zip in a zip is not opened |
| Paths in a zip | Only the last part of a name is kept, and only to show it |
| A chain of 10,000 definitions, each below the one before: OIDs that fill the memory | OIDs of at most 128 numbers, checked before parsing |
| A chain of types: the parser calls itself for each and runs out of stack | 20,000 definitions per file and 300,000 in all, and a stack that has room for as many |
| A panic in the parser | It ends in its own thread |
| Taking forever | 30 seconds, then an error. A thread cannot be stopped, so nothing else is read until it is done |

`files_made_to_break_the_reader` in the crate's tests has them.

## API

`GET /api/v2/mibs` lists everything, `POST` adds (each file has its own result),
`DELETE /{id}` deletes. `GET /tree?at=`, `/search?q=` and `/modules/{name}` look things
up. Everyone may read.

## The SNMP tool

`POST /api/v2/hosts/{id}/tools/snmp` (`api/snmp_tool.rs`) asks a host's device for a value
or for everything below a name.

- It needs `tools.use` on the host, goes only to the host's own address and with the
  credential that works there, and only reads.
- At most 2,000 values in 25 seconds, two at a time for everyone.
- Each use is in the audit log with what was asked, not with what came back.
- Where devices keep passwords neither the value nor the rest of the number is shown, to
  nobody: a row can be called by one. Two things tell: the lists in `sentinel_profiles::format::secret`
  (SNMP's own communities, users and trap targets, `entLogicalCommunity`, and RADIUS, TACACS+,
  communities and users of FASTPATH switches such as EdgeSwitch, NETGEAR and Dell), which work
  without a MIB file, and a text whose name in a MIB says so (`mibs::names_secret`).
  Neither can be a check, as what a check reads is kept.
- A password at a place that is on no list and that no MIB file names is shown. Add such a place
  to the list.

## Checks out of a MIB

`/api/v2/snmp-checks` (`api/snmp_checks.rs`, `custom_checks.rs`), for `settings.manage`. The way
of the page:

1. `POST /look` with a host and a module asks the device for everything in it and
   answers with what it has. The useful values come first, each with a check that is
   ready to be given back (`check`).
2. `POST /profile` with the chosen checks makes a device profile file. Nothing is saved.
   A device whose profile ships gets a new one, which builds on that and is for its
   `sysObjectID`. One that has a profile of people's own gets the checks added to that
   file; its comments and order stay.
3. The page shows `POST /device-profiles/preview` (which hosts would get it), tries it
   with `/device-profiles/test` on one device, and saves it with `PUT`.

So a custom check is a profile's check like any other: offered on every device of the
model, with thresholds, rules and graphs.

**Guesses** are only a start for the person, who sees all of them:

- *Useful*: a number with a unit whose name says temperature, load, charge and the
  like, or words of which one is bad. Settings (writable) and counters are not. A
  counter cannot be a check: it only goes up.
- *Words*: `failed` is critical, `degraded` a warning, `notPresent` means that there is
  no check, `true` is bad for `needsReplacing`. A word that does not tell has `state:
  null`; the page has to ask, or it counts as unknown.
- *Units*: `0.1 Volt DC` becomes V with a scale of 0.1.
- *Rows* are named by the column of the same table whose name has `name`, `descr` or
  `label` in it.

## The pages

`web/src/pages/SnmpChecks.tsx` and `SnmpTree.tsx`, with `web/src/snmp/`.

- **A host, not a model, is asked.** Which hosts are of the same model is known from the
  preview of the profile, and shown before anything is saved.
- **Starting** (`StartDialog`) saves the profile, then goes host by host: `/device-profiles/test`
  says what the device has, and `POST /hosts/{id}/services` adds what is not there yet. A
  host that fails does not stop the others. A check is found again by the number it
  reads (`metricsOf`), as the server picks the metric.
- **A word without a meaning** has to be answered before anything starts.
- **`usual`** (warn when it changes) works next to `states`, on words that are fine.
  The sentence about a backup path is only for the metrics in `PATHS` (`devices/health.rs`).
- What traps do waits for the event rules (phase 7); they are only listed.
