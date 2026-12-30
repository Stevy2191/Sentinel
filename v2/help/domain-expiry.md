# Domain expiry

A **Domain expiry** service (kind `domain`) watches when a registered
domain name runs out, so a forgotten renewal never takes your website and
email offline. Sentinel asks the registry over **RDAP** (the modern,
structured lookup) and falls back to **WHOIS** for registries that have
no RDAP service yet.

Each check records **days left** (d).

To watch only a domain: **Monitor > Hosts > Add host**, choose **Domain name**,
type it and save. See [Add something to monitor](add-a-device.md).

## Settings

Everything has a default, so a domain check on a host with a DNS name
needs no settings: it watches the last two parts of the host's name, so
`www.example.org` watches `example.org`.

| Setting | Default | |
| --- | --- | --- |
| Domain (`domain`) | the last two parts of the host's DNS name | Set it when the domain has more parts, such as `example.co.uk` or `example.com.au`, or when the host has only an address |
| Warning when fewer days are left than (`warn_days`) | 30 | 1 to 365 |
| Critical when fewer days are left than (`crit_days`) | 7 | 0 to 365, not above the warning days |

## How often it runs

Registries limit how often they can be asked, and an expiry date rarely
changes. A new domain check runs within about a minute, then **at most
every 12 hours**, and after a failure tries again **at most every hour**.
A shorter check interval in
[Thresholds and settings](thresholds-and-settings.md) is raised to these
for domain checks only; see [Check scheduling](check-scheduling.md).

## What each result means

- **OK**: more days left than the warning limit. Example: `OK: Domain
  example.org expires in 240 days (2027-08-13), registrar Example
  Registrar (from RDAP).`
- **Warning**: fewer days left than `warn_days`.
- **Critical**: fewer days left than `crit_days`, or the domain has
  already expired. Example: `CRITICAL: Domain example.org expires in 3
  days (2027-08-13) (from WHOIS), limit 7 days.`
- **Unknown**: the expiry date could not be found: the registry did not
  answer or limited Sentinel, the registry says the domain is not
  registered, its answer has no expiry date (some country registries never
  publish one), or there is no domain to look up. A failed lookup is
  **never** critical, because it says nothing about the domain itself.

Once you renew, the next check sees the new date and the problem clears
by itself. If you need it sooner, use **Check now**.

## Good to know

- The Sentinel server needs outbound HTTPS (port 443) to reach the RDAP
  services and `data.iana.org`, and outbound TCP port 43 for WHOIS. These
  lookups do not use a proxy.
- The list of RDAP services is downloaded from IANA once a day.
- Some registries (for example several country-code domains) answer only
  WHOIS, and their date formats vary. If yours shows "has no expiry date",
  the registry does not publish it: watch that domain another way.
- Watch each domain once, not on every host under it: add the check to
  the host that best stands for the domain, such as your main website.
