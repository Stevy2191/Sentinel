# Security policy

Sentinel monitors networks and can hold credentials and write access to
switches, so security reports get priority here.

## Reporting a vulnerability

**Please do not open a public issue, pull request or discussion for a
security problem.** Public reports tell attackers about a weakness before
installs can be fixed.

Report it privately instead:

1. Go to the repository's **Security** tab.
2. Choose **Report a vulnerability** (GitHub private vulnerability reporting).
3. Describe the problem, the version or commit, how to reproduce it, and
   what an attacker could do with it.

Only the maintainers can see the report. If you cannot use GitHub's form,
open a public issue that says only "security contact requested", with no
details, and a maintainer will reach out.

## What happens next

- We aim to confirm receipt within **3 business days** and give a first
  assessment within **10 business days**.
- We work on the fix in a private security advisory and may invite you to
  it. Please keep the details private until a fixed release is out.
- When the fix ships, the advisory is published with credit to you unless
  you prefer to stay anonymous.

## Supported versions

| Version | Security fixes |
| --- | --- |
| `main` (current release) | Yes |
| Sentinel 2 (`v2` branch, in development) | Yes, before its first release |
| Older commits and forks | No; please update to `main` |

## In scope

Anything that lets someone bypass sign-in, MFA, roles or site limits; read
or change data they should not; reach the server's credentials, encryption
keys or backups; run commands or make the server send requests where it
should not (SSRF); or push changes to monitored devices. Issues in
third-party dependencies are welcome too when Sentinel is affected.

## Out of scope

Findings that need an attacker who already has administrator rights or
shell access to the server, denial of service through traffic volume alone,
and reports from automated scanners with no demonstrated impact.

## Keeping details out of the public repo

Issues, pull requests and commits in this repository are public. Do not
post real hostnames, IP addresses, credentials, network layouts or logs from
a live network in them. Use example values (`core-sw-01`, `10.20.0.0/16`,
`example.org`).
