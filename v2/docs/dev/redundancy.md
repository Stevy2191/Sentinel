# Links of a site and redundancy (developer notes, phase 3 F)

## Circuits

Code: `migrations/0076_circuits.sql`, `sentinel_store::circuits`,
`src/api/circuits.rs`. Tests: `tests/redundancy.rs`.

A circuit is an internet line or a link to another site. It belongs to a
**site** (a folder with `is_site`) and has what people need when it is down:
provider, circuit or account number, phone number, what was ordered.

- **Its state is never stored.** It is that of the port it is plugged in:
  `up`, `down`, `off` (turned off on the device) or `unknown`. A port says
  nothing while its device is down or does not answer over SNMP, so then it is
  `unknown`, not the last that was seen.
- **Speed**: what was ordered, else that of the port. `load_pct` is the busier
  direction. In is toward the site, as the port is on the site's own device.
- **The port can be on a device of another site**, such as the core switch at the
  other end. Who may not see that device gets `port_hidden` instead of its name,
  and the port stays when that person saves something else.
- Reading needs the site in one's scope, changing it `inventory.edit` everywhere, as
  for the site itself. A folder that stops being a site keeps its circuits; they are
  back when it is one again.
