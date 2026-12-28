# Nagios import

Bringing over a Nagios setup (phase 2, G1) and running both side by side
(G2). For people: `help/moving-from-nagios.md`.

## The parts

| Part | What |
| --- | --- |
| `crates/sentinel-nagios` | Reads the files: definitions, templates, `resource.cfg`, command lines, plugin options. Pure, knows nothing of Sentinel |
| `nagios/checks.rs` | What one check becomes: a kind with its settings, something that waits, or a reason. Pure |
| `nagios/plan.rs` | The whole import from the files, the choices and what is here already. Pure |
| `nagios/import.rs` | Loads what is here, and does the plan in one transaction |
| `sentinel-nagios`, `log.rs` | Outages in `nagios.log`, and the times it covers. Pure |
| `nagios/compare.rs` | Those beside Sentinel's problems (G2) |
| `api/nagios.rs` | `POST /api/v2/nagios/preview`, `/import` and `/compare` |
| `web/src/pages/NagiosImport.tsx`, `NagiosCompare.tsx`, `web/src/nagios/` | The pages |

## Look, then do

Nothing is kept between the two requests: the page sends the files both
times. The plan has a `preview_id`, a hash over the files, the choices and
everything the plan says. The import works the plan out again inside its
transaction and stops with 409 when the hash differs, so it only ever does
what the person saw. The files can hold passwords, which is why they are not
stored, and why the plan and its messages never repeat what a command was
given: only names of commands, options and hosts.

Both routes take up to 32 MiB (the rest of the API 1 MiB), and check
permissions before they read the body. They need `inventory.edit`
everywhere, `users.manage` and `settings.manage`.

Everything is made by the same code as by hand (`Hosts::create_in`,
`Services::create_in`, `parents::set_in` and so on), so the same rules and
audit entries apply. `hosts.nagios_import` sums it up. 500 hosts with 3,000
checks take about 18 seconds in a debug build (`tests/nagios.rs`).

## Rules worth knowing

- **Which host is it?** The same name in any case; else the same address,
  if only one host here and one in the files have it. A host here gets the
  checks it lacks; its parents and settings stay.
- **Circles** can only be among new hosts and services, since those here
  keep what they have. The plan leaves out the link that would close one.
- **A check of another address** than its host's is refused, except for
  websites and DNS names, which say themselves what they ask.
- **Loopback** hosts are the Nagios server itself and are left out.
- **Unknown options** refuse the check rather than guess.

`nagios_links` keeps which host or service each Nagios name became, those
that were here before too. The comparison with `nagios.log` (G2) reads it.

## `check_snmp`

It becomes a check of one value (`devices/single.rs`). Names are looked up in the
MIB library (`World.mibs`), so the check holds only numbers. Nagios' ranges mean
"outside of", ours "from", hence one more or less for whole numbers without a
factor. Communities, users and passwords are never read out of the command line.
Other SNMP plugins stay `Waits::Snmp`: the device's profile covers what they do.

## Adding a check

When Sentinel learns something new, map its plugins in `named` in
`nagios/checks.rs`, list their options there (as in the plugin's own
`--help`), and add the plugin to the table in the help article. The settings
go through the same `check_params` as a check made by hand; if they do not
pass, the import says why instead of failing.

## Side by side

`log::read` turns hard states into outages. `compare` lays them beside
`problems` with an empty `trigger` (triggers have no equal in Nagios),
through `nagios_links`, or by name where there is no link.

- Two outages are the same when they overlap or come within 15 minutes of
  each other (`SLACK`): Nagios's begins at the last retry, and the two check
  at different moments. One can match several, as when Nagios saw it come
  and go.
- **An outage only one side has counts only when both were watching.** That
  leaves out times no log file covers (two hours of silence, `SILENCE`;
  Nagios writes every hour), Nagios being stopped, the time before the host
  or service was in Sentinel, and pauses. The 15 minutes at either end of
  such a time are not judged.
- What the log never names is not compared: Nagios does not check it.
- Sentinel being off is not known here, so it shows as only Nagios.

The browser sends only the lines that matter and one in half an hour
(`slimLog`), so months of log fit in a request. Keep its list of lines in
step with `line` in `log.rs`.
