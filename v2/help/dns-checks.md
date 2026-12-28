# DNS checks

A **DNS** service (kind `dns`) looks up a name and checks the answer:
that the name resolves, that the answer holds the values you expect, and
how long the lookup took. Use it to watch your own DNS servers, to catch
a record that was changed by mistake, or to check that a public name
still points where it should.

Each check records the **response time** (ms) and the number of
**answers**; SOA lookups also record the zone's **serial**.

## Settings

Everything has a default, so a DNS check on a host with a DNS name needs
no settings: it looks up the host's own name (A record) with the Sentinel
server's normal resolvers.

| Setting | Default | |
| --- | --- | --- |
| Name to look up (`name`) | the host's DNS name, or its address | For PTR (reverse) lookups an address such as `10.20.0.10` is turned into its reverse name for you |
| Record type (`type`) | A | A, AAAA, CNAME, MX, TXT, NS, SOA, PTR or SRV |
| DNS server to ask (`server`) | the server's own resolvers | An address such as `10.20.0.2`, or `10.20.0.2:5353` for another port |
| Values the answer must contain (`expect`) | none | A list, such as `["10.20.0.10"]` or `["10 mail.example.org"]` |
| The answer must be exactly these (`expect_only`) | off | Anything else in the answer is critical |
| Compare the serial on every name server (`check_serials`) | off | SOA lookups only, see below |
| Warning when the lookup takes (`warn_ms`) | none | |
| Critical when it takes (`crit_ms`) | none | |

Expected values are compared without regard to case or a final dot, so
`Mail.Example.org.` matches `mail.example.org`. How answers are written:

| Type | Example answer |
| --- | --- |
| A, AAAA | `10.20.0.10` |
| CNAME, NS, PTR | `www.example.org` |
| MX | `10 mail.example.org` (preference, then server) |
| TXT | `v=spf1 mx -all` |
| SRV | `0 5 5060 sip.example.org` (priority, weight, port, target) |
| SOA | `ns1.example.org hostmaster.example.org 2026121901` (primary, contact, serial) |

## What each result means

- **OK**: the name has records of that type, every expected value is
  there, and the lookup was fast enough. Example: `OK: www.example.org A:
  10.20.0.10, 10.20.0.11 (12 ms).`
- **Warning**: slower than `warn_ms`, or (with `check_serials`) the name
  servers disagree on the serial or one of them did not answer.
- **Critical**: the name does not exist (NXDOMAIN), has no record of that
  type, an expected value is missing (or, with `expect_only`, an
  unexpected one is there), no answer in time, the server refused or
  failed, or slower than `crit_ms`. For example `CRITICAL: www.example.org
  A: 10.20.0.11 (9 ms), but 10.20.0.10 was not in the answer.`
- **Unknown**: the settings are not valid, or there is no name to look
  up.

Every check asks again: Sentinel keeps no DNS cache of its own, and the
server's hosts file is ignored, so the answer is what DNS says now.

## Watching a zone's serial

Every name server of a zone should serve the same copy of it. When a
secondary server stops receiving updates, its SOA serial falls behind and
people get old answers from it, often unnoticed for a long time.

Set `type` to `SOA`, `name` to the zone (for example `example.org`) and
turn on `check_serials`. Sentinel then lists the zone's name servers (its
NS records), asks each one directly for the SOA, and warns when the
serials differ: `WARNING: example.org SOA: ... (8 ms), but the name
servers disagree on the serial (ns1.example.org 2026121902,
ns2.example.org 2026121801).` Right after a change the secondaries can
lag for a few minutes, so a single warning is normal; a warning that
stays is not.

How often checks run and how many failures it takes before a problem
opens are explained in [How checks are scheduled](check-scheduling.md).
