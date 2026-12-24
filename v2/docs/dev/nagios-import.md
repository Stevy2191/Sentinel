# Nagios import

Bringing over a Nagios setup (phase 2, G1). For people: `help/moving-from-nagios.md`.

## The parts

| Part | What |
| --- | --- |
| `crates/sentinel-nagios` | Reads the files: definitions, templates, `resource.cfg`, command lines, plugin options. Pure, knows nothing of Sentinel |
| `nagios/checks.rs` | What one check becomes: a kind with its settings, something that waits, or a reason. Pure |
| `nagios/plan.rs` | The whole import from the files, the choices and what is here already. Pure |
| `nagios/import.rs` | Loads what is here, and does the plan in one transaction |
| `api/nagios.rs` | `POST /api/v2/nagios/preview` and `/import` |
| `web/src/pages/NagiosImport.tsx`, `web/src/nagios/` | The page |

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

## Adding a check

When Sentinel learns something new, map its plugins in `named` in
`nagios/checks.rs`, list their options there (as in the plugin's own
`--help`), and add the plugin to the table in the help article. The settings
go through the same `check_params` as a check made by hand; if they do not
pass, the import says why instead of failing.
