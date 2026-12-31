# Threat model (phases 1 to 4A)

Tasks G3 (phase 1), P2-H2 (phase 2), P3-J3 (phase 3) and P4-J3 (phase 4,
round 4A). Sentinel is a tier-0 system: it holds credentials for devices
and, from phase 8, may hold write access to switches. Anyone who takes it
over can watch and later change the network. This page lists what we
protect, who we defend against, where the trust boundaries are, what
defends each one today, and what is left open. Review it at the end of
every phase; a new boundary (agents in phase 5, port actions in phase 8)
gets its own section before it ships.

## What we protect

| Asset | Where it lives | Why it matters |
| --- | --- | --- |
| Secret key (`secrets.key`) | Secrets volume, mode 0600 in a 0700 folder, owned by the server user | Unseals every stored credential (HTTP sign-in passwords, header values, SNMP and SSH sign-ins) |
| Sealed secrets | `services.config` and settings, AES-256-GCM with the key above | Device and site credentials |
| Device credentials | `credentials.secrets`, one sealed JSON object each | Reads every device it is used on; v1 and v2c communities cross the network in the clear |
| Alert channel secrets | `alert_channels.secrets`, one sealed JSON object per channel | A token can post as Sentinel; a webhook address is a token itself |
| Keys and tokens of AI assistants | SHA-256 hash in the database; shown once | Read what Sentinel knows of the network; propose changes |
| Changes that AI assistants propose | `assistant_proposals`, sealed | Say what will change |
| Changes that wait for review | `pending_changes`, sealed | Can hold a new channel's token |
| Backups | `/var/lib/sentinel/backups`, encrypted | Hold everything above, the secret key too |
| Backup key (`backup.key`) | Beside the secret key, and with whoever keeps it | Opens every backup |
| Accounts | `users` (Argon2id hashes), TOTP seeds sealed, passkeys, recovery codes hashed | Who can change what |
| Session and API tokens | Only SHA-256 hashes in the database; the token is shown once | A token is the user |
| Push tokens | SHA-256 hash in the database; the token is in the URL | Lets a script report on its own check |
| The server's agent key | `agent_server_key`, sealed with the secret key | Whoever has it can give agents orders in Sentinel's name |
| Agents | Only their public keys (`agents`); the private one never leaves its host | Say how a host is |
| Install tokens | SHA-256 hash in the database; shown once | Let a new server in without a person |
| Audit log | `audit_log`, hash chained | Shows who did what; tampering must show |
| Monitoring data | Metrics, problems, state | Wrong data hides an outage |
| Availability | The server and its database | Sentinel down = nobody is told about outages |

## Who we defend against

1. **Someone on the network with no account** (the default attacker): an
   infected PC on the same VLAN, or anyone reaching the reverse proxy.
2. **A signed-in user going past their role or site scope**: a help desk
   account trying admin actions, or a site-limited user reading another
   site.
3. **A malicious web page in a signed-in admin's browser** (CSRF, clickjacking).
4. **A hostile or compromised monitored device**: answers with huge,
   malformed or script-bearing data (HTTP bodies, DNS answers, cert
   fields, ping replies).
5. **A stolen backup** or a copy of the database without the key.
6. **A compromised dependency** (crate or npm package).

7. **Someone who reads an alert they should not**: a forwarded email, a
   shared Teams channel, a public ntfy topic.
8. **An outside service that alerts go to**, or whoever answers in its
   place: odd answers, redirects, secrets sent back in an error.

Out of scope: a root user on the Sentinel host (they can read
the key; host hardening is the installer's job, see the install guide),
and physical access.

## Trust boundaries and defenses

### Browser and API clients -> server (HTTP)

- TLS ends at the reverse proxy. `SENTINEL_TRUSTED_PROXIES` decides whose
  `X-Forwarded-*` headers count (default loopback only); the client IP in
  logs and the audit trail comes from there (`docs/dev/security.md`).
- Every route but sign-in, setup, password reset, invitation, the
  acknowledge link, passkey
  sign-in, push and `/health` needs a session or API token. Checked by a
  test over every documented endpoint
  (`tests/api.rs`, `everything_but_a_few_needs_a_sign_in`), which lists the
  open ones; and read by hand in G3 and H2: each signed-in
  handler calls `require*`, filters by `access.scope`, or only touches
  the caller's own records.
- Roles and site scopes (`access.rs`): permission per action, folder scope
  per host; checks run in the handler before any change and are tested
  in `tests/roles.rs` and friends.
- What shows or changes every site at once (alert channels and actions,
  earlier versions, the Nagios import and comparison, the device Sentinel is plugged into) also refuses people
  who are limited to some sites: `Caller::require_all_sites`. Server
  settings, time periods, tag groups and Help articles belong to the whole
  install, so *Manage settings* reaches them whatever the person's sites
  are. The settings that decide where password reset links go, and
  Microsoft sign-in, take an Administrator (`SettingDef::admin_only`).
- The acknowledge link in alerts works without a sign-in: whoever reads
  the message can silence the repeats of the problems in it, once, within
  a day. It is signed, can do nothing else, is in the audit log, and the
  others are told that somebody is on it. Set
  `alerts.ack_link_hours` to 0 to have none ([alerts.md](alerts.md)).
- Body limit 1 MiB on the API; JSON only for changes (415 otherwise).

### Sign-in and sessions

- Passwords: 14+ characters, breached-password check (k-anonymity
  range query, fails open with a warning), Argon2id with a small number
  of hashing lanes so a flood queues instead of running the box out of
  memory.
- Lockout per account after repeated wrong passwords (15 minutes).
  Unknown names, wrong passwords and locked accounts take the same time
  and give the same answer (G3 fixed the locked case, which skipped the
  hash and so answered faster).
- MFA is on by default for local accounts (TOTP or passkey, recovery codes).
  An administrator can turn it off per account, and the first account starts
  without it (owner, 2026-12-28): those rest on the password rules and the
  lockout alone. Audited.
- The second step is asked for at sign-in only and covers the session (owner,
  2026-12-29). Accepted: whoever sits down at a browser that is left signed in, or
  steals its cookie, can do what that person may, also to accounts and
  secrets. What limits it: the cookie rules below, the idle timeout (8 hours unless
  changed), the audit log, and that a new password takes the current one. API tokens still
  cannot change accounts, settings or secrets (`Caller::require_person`).
- Sign in with Microsoft (`microsoft-sign-in.md`): code flow with PKCE,
  state and nonce sealed in the browser's own cookie; signature, issuer,
  tenant and audience checked; people matched by tenant and object id,
  never by name or email; only listed groups get in; 12-hour sessions; at
  least one local administrator stays.
- Active Directory (`active-directory.md`): LDAPS with the certificate checked, an account that
  only reads, no built-in administrator groups; an empty password never reaches the server;
  only people in listed groups have a password tried, and Sentinel stops before the domain locks
  them; Sentinel's own second step always; someone turned off there is out within 15 minutes.
- Local accounts can be limited to networks, and the other administrators hear of each sign-in
  of one.
- Session cookie: random 256-bit token, `HttpOnly; SameSite=Strict`,
  `__Host-` prefix and `Secure` over HTTPS; 30 days sliding, idle timeout
  (`security.session_idle_minutes`, default 8 h); sign-out everywhere and
  per-session sign-out. Password reset ends every session.
- Setup code: printed in the server log only, hashed at rest, five wrong
  tries replace it; setup closes once the first admin exists.
- The setup code can also restore a backup of another Sentinel, whose key
  comes with it (`/setup/restore`). It opens one upload; from then on the
  upload's id, 128 random bits, is enough. Each part and the restore itself
  are refused once an account exists, before the part is read. A wrong code
  and each upload are in the audit log.

### CSRF and browser hardening

- No CORS. Changes need a same-origin `Origin` (or `Sec-Fetch-Site`), and
  a JSON body, on top of `SameSite=Strict`.
- CSP without `unsafe-inline`, `X-Frame-Options: DENY`, `nosniff`, COOP
  and CORP, HSTS over HTTPS, `no-store` on the API.
- The UI never renders device data as HTML: React escapes text, Help is
  built from our own Markdown at build time.

### Server -> monitored devices (probes)

- Device answers are untrusted input: HTTP bodies read up to 1 MiB, DNS
  answers capped, every text shown is escaped, nothing from a device is
  run, and expressions (triggers, rules) are parsed by our own parser with
  no code execution.
- No external processes: ping, traceroute, DNS and HTTP are done in Rust.
  The one exception is PostgreSQL's own `pg_dump` and `pg_restore` for backups, in one
  module, without a shell and with fixed arguments; `clippy.toml` refuses
  `Command` anywhere else ([backups.md](backups.md)).
- Certificate checking is on by default; turning it off is per check and
  shown on the check.
- Probing internal addresses is the product's job, so SSRF in the usual
  sense is accepted: who may add or change checks is limited by role, and
  every change is audited.

- A saved password or token of a website check goes only to the server it
  was typed for: another address asks for it again, and a sign-in that is
  turned off along the way loses it (H2). Accepted: a check whose address
  is only a path follows the host's own name, so whoever may edit the host
  could point it elsewhere; that is audited.

### Server -> network devices (SNMP, phase 3)

- Sentinel only reads: `sentinel-snmp` has no SET, and a test looks for one
  (`tests/read_only.rs`).
- A credential goes only to hosts in its *places* (`Places::usable`,
  [credentials.md](credentials.md)). Accepted: whoever may add hosts in one of
  those places can give one the address of their own computer. With v1 and v2c the
  community arrives there readable; with v3 only what lets them guess the password
  offline. So: v3 with long passwords where devices can, narrow places, and a
  community that may only read.
- UDP answers can be forged by someone on the path, v1 and v2c without effort. They
  can hide an outage or invent one, not more. v3 with encryption prevents it.
- One poll has a deadline and a most of values, one device at a time; what a device
  sends that makes no sense is left out and does not cost the rest of the poll.
  Texts lose control characters, characters that cannot be seen, and what turns the
  direction of the text around, and have a longest length.
- Passwords that a device tells over SNMP (communities, users, targets of traps) are
  not shown by the SNMP tool or the MIB pages and refused in checks and device
  profiles: `sentinel_profiles::format::secret`. Makers' own places are only known by
  their names, and only when their MIB is there. A community that may read
  everything lets its holder read those too: that is the device's to limit.
- The network tools ask from inside the network, so they could be used to scan it. They
  reach hosts on which the person has *Use tools*, and other addresses only with that
  permission everywhere; port and certificate checks also need the target in a list of an
  Administrator, empty at first. Never this server itself or cloud metadata addresses.
  Limits on runs, and every start and refusal in the audit log
  ([network-tools.md](network-tools.md)).
- The SNMP tool takes *Use tools* on the host, asks with the credential that works
  for it, never says it, and is in the audit log.

### Server -> network devices (SSH, phase 4)

- Sentinel types a fixed list of commands that read. No text from a setting, a
  profile, an import or the API becomes a command; `sentinel-ssh/tests/fixed.rs` has
  the list, and fails when another crate speaks SSH.
- Ping and traceroute are the only commands with something filled in: IPv4 addresses
  and a number, as types and not as text. The target passes the same checks as a tool
  on the server, the address to ask from must be the device's own, and the caller needs
  *Use tools* on the device. So a switch in a closed VLAN is no way for a person to
  reach what they may not ask from the server.
- The device's key is remembered at the first sign-in. With another one, neither the
  user name nor the password is sent until a person accepts it, and the audit
  log says so. Accepted: at the very first sign-in nobody can tell a wrong device from the
  right one, and each password meant for that place is tried until one works.
- So a host that a *rule* added gets no SSH password by itself. Any computer can say
  that it is a switch. The first copy waits until a person asks for it on that host
  (state `first_by_hand`), and "Back up all now" leaves it out.
- A credential goes only to hosts in its *places*. Accepted, as for SNMP: whoever may
  add hosts there can name their own computer, and a **password** arrives there
  readable. So: narrow places, a user that can only read, and a private key where
  the device takes one, since that cannot be reused.
- A person's own credentials (`user_credentials`) have no places. Instead, their owner
  says yes to each device once, by its SSH key; before
  that, not even the user name is sent. A host whose address somebody changes to their own
  computer has another key, so the owner is asked again. What others accepted (`ssh_keys`) does not count.
- They are looked up by owner and id together, so another person's id is "not found",
  for administrators too. API tokens get 403. The audit log has no name or user of them.
- An administrator can give somebody a new password, or change their address and have a
  link sent there, and then sign in as them. Both delete that person's own
  credentials and devices. Accepted: whoever has the server and its secret key can read them,
  as every sealed secret.
- Old encryption is off. It is allowed for one host or folder, by someone with
  *Edit inventory*; new encryption still goes first.
- What a device sends has a longest size, number of lines and time, and loses its control
  characters. One session at a time per device, and it is closed again.
- The configurations it keeps hold passwords, some of them easy to turn back. They are
  sealed with the secrets key, bound to their host. Who sees the host sees them with secrets blanked out
  (`sentinel_configs::secrets`); the whole text takes *See secrets in configurations*
  and an audit entry that is written first. No API token has it.
- Blanking works by the names of commands. A secret in a command we do not know shows, as
  does one that somebody wrote in a description. Accepted; add the command there.
- A configuration rule is matched against the text with its secrets, so that "no community
  *public*" works. Whoever has *Manage settings* could therefore guess at a secret,
  one rule at a time. Accepted: that permission is for administrators, every change of a rule is in the audit
  log, and the lines shown for a broken rule are blanked out.

### Server -> whole ranges (discovery scans, phase 4)

- A scan, a rule and a policy take *Edit inventory* for all sites. Only private ranges,
  and public ones that somebody named as their own; never this server, link-local
  addresses (cloud servers keep secrets there) or multicast. The number of packets a second is limited.
- What answers is unknown, so everything it says is text with a longest length, without control
  characters or characters that cannot be seen. React writes it as text; the map's SVG
  and CSV files escape it.
- A scan sends the SNMP credentials of the folder it is for. Accepted, as above: v2c is
  readable for whoever answers. SNMPv3 goes first.
- A device can claim the address or serial number of another one. That can hide or join
  entries in the inbox. Accepted: it changes no host, and the scan shows what it saw.
- Rules add with a daily limit, never an ignored or deleted device again, and the audit log names the
  rule.
- "Look at this device" (one host or a list) takes *Edit inventory*, refuses the same
  special addresses, and is in the audit log.

### Server -> what the network tools and outside services ask

- Tools take *Use tools*. Port and certificate checks go to hosts the person sees and to the list in the
  settings, never to `tools::targets::never`. The address that was checked is the one that is
  asked, so a DNS name cannot change in between.
- Accepted: a host's own addresses count, also those it only says it has. Somebody
  limited to one site who also controls a device there could reach a port check to an address of
  their choice. It says open or closed, and is in the log.
- A status page is asked like a website check, with redirects, by people who may add such
  checks anyway. Accepted. What comes back is parsed with limits, and only its names and states are shown.

### Files from outside: device profiles, MIBs, exports

- A device profile says what is read and nothing else: no commands, no scripts, no
  other hosts. Unknown fields are refused, patterns have a longest size.
- MIB files are only parsed, by a library in Rust, one at a time, off the main
  threads, with limits for bytes, depth and definitions ([mibs.md](mibs.md)). A zip is
  unpacked in memory; the names in it are never paths.
- An export has no secrets. An import takes *Edit inventory*, *Manage settings* and
  *Manage credentials* for all sites, as a rule can say
  which credentials hosts use.

### Server -> alert channels and other outside services

- One client for all of them, `sentinel-notify`'s `Outbound`: no
  redirects at all, 10 seconds, 64 KiB, certificates always checked,
  secrets only over https (or to this same machine), proxies from the
  environment ignored. Microsoft sign-in uses it too.
- Text from devices is plain text until the channel escapes it for its own
  format: HTML in email, Markdown in Webex, JSON in webhooks (parsed
  before macros are filled). A device's name cannot add a link, a mention
  or a field.
- Answers and errors land in the delivery log with tokens, header values
  and the path and query of the address taken out; since H2 also an
  `Authorization` header that a server repeats.
- The API never returns a channel's secret, and a kept secret cannot move
  to another server (`merge`). The same holds for the mail password.
- Changing a channel takes *Manage settings* for all sites.
- The address search (`maps/search.rs`) sends a site's address to OpenStreetMap, only when someone
  chooses Search. Only an Administrator can name another server, as the setting starts with `maps.`; the answer
  is read as places and nothing else of it is shown.
- Anyone who is signed in can add an address or phone number to their own
  media and send a test there: one per half minute and 30 a day per person
  (H2), since texts cost money. The log says who.
- Whoever reads a person's alerts sees what that person may see and can
  acknowledge in their name. So changing somebody else's media takes what
  changing their account takes: a role and sites at least as wide (H2).
- People only hear of hosts they may see. A shared channel hears of all
  that its action matches, which is up to whoever sets up the action.

### Changes that wait, and earlier versions

- A waiting change is run again with the rights of whoever activates it,
  in the same transaction as the check that nothing changed since they
  looked. An API token can leave a change, not activate one.
- Saved versions hold no secrets. A restored channel whose secret is gone
  has to be given one again.

### AI assistants (MCP)

An assistant reads what devices and people wrote, and anything there can try to
talk it into something ("ignore your instructions and ..."). So we count on it
being misled, and on its key being stolen:

- Off until an administrator turns it on; off stops every one of them.
- Each has its own key and is nobody's account. The key opens only `/mcp`, API
  tokens are refused there, and one click shuts one out from its next question
  on, with all that it has waiting. Unused for 90 days, it is shut out by itself.
- An app that signs in (OAuth) gets such an assistant too, only after an
  administrator says yes on Sentinel's page. The answer goes only to Claude,
  ChatGPT or a program on that person's computer; codes and refresh tokens work
  once, and one that comes back later signs the app out. **Accepted:** somebody
  can send an administrator a link to that page. It says who asks and to go on
  only if they started it, and the choice at the start is "Only look".
- One that only looks can do nothing else. Another also tests. Everything
  more, down to a comment, is a proposal, and only an administrator in a browser
  can say yes. No setting takes that away.
- What a proposal does is told in Sentinel's words, next to the assistant's own
  reason, with each field before and after. It does not run if those fields
  changed since.
- Secrets never reach it: they are blanked in every answer, and refused in
  every proposal. Deleting, people, sign-ins, backups and server settings are
  not possible at all.
- A test may not look up a DNS name that Sentinel does not know: the name could
  carry data to whoever runs that domain.
- 120 requests a minute, and everything it does is in the audit log.

**Accepted:** what it reads goes to the company behind it. The person who says
yes has to read what they say yes to.

### Your own Help articles and Nagios files

- Articles are Markdown from people with *Manage settings*; raw HTML shows
  as text, the result is sanitized (`ammonia`), links go to http, https and
  mailto only, and pictures only come from the install itself. Pictures
  are PNG, JPEG, GIF or WebP by their content (no SVG), 5 MB each and
  200 MB in all, and need a sign-in.
- Nagios files are parsed in memory and never stored; no command in them
  is run, and the password of an imported website check is sealed like one
  typed in.

### Push URLs (scripts -> server)

- The URL token is the credential: 32 random bytes, stored hashed,
  rate limited per check and per client for unknown tokens.
- G3: the request log now writes push paths as `/api/v2/push/…` so the
  token does not end up in Sentinel's logs. Reverse proxies log full
  paths too; the push Help article says to keep proxy logs as private as
  the URLs.

### Agents (servers -> Sentinel, phase 5)

One address without a sign-in, `POST /api/v2/agent`. Details:
[agent.md](agent.md).

- Every message is signed with the agent's own key, for this server only, and
  has a number that goes up. A stranger, a message sent again and one meant for
  another server are refused.
- Answers are signed too, so a proxy in between can block an agent and not give
  it orders.
- A new agent is only trusted with a good install token, or after a person
  approved it. Until then nothing it reports is kept.
- Two machines with one key are noticed; both lose their trust.
- Revoking, approving and making a token need a person and are in
  the audit log. A revoked key never works again.
- What is inside is unpacked only after the signature, the trust and the number
  are checked, and never beyond 8 MB.
- At most 20 wrong messages or unknown agents a minute from one address, and at
  most 500 agents that wait.
- An update of the agent is installed by a service of its own on the host, as
  root or the system. It trusts neither the server nor the agent: it copies the files out of the
  agent's folder, takes only what Sentinel's release key signed, and nothing older
  than what is there. The server can say "update now", and not what to install.
  The release key is in the GitHub repository's secrets, not on a Sentinel server.
- The button that updates Sentinel gives its container no rights on the host: it can
  only ask a service of the host for the published image. See `updates.md`.
- Who may change a host can ask its agent what is at a path: whether it is there, how
  many files, how large, and the name of the newest. Never what is in a file, only what
  the agent's own account may see, and never on another server. The same person can ask
  which programs run: names, how many and their memory, never command lines.
- A check of a log file does show lines of a file. So the agent reads only in folders that somebody allowed as root
  on the host itself (`logs` in `agent.toml`, none at first), and the server cannot add one. Links are resolved
  before that is decided, and the agent's own folder with its key is never allowed. Whoever can see the host in Sentinel
  can read the lines that were found, and they go into alerts.
- The agent runs scripts that somebody put in one folder of the host. The server cannot add, change or name one.
  On Linux the agent runs a file only when it and its folder belong to root and nobody else may write to them; on Windows
  only administrators may write there. They run as the agent's account, with its few rights.
- What is left: an agent on a host that was broken into can report lies about
  that host, and only that one. Whoever can push to the repository or change its
  secrets can sign a release.

### Service desk (Zoho Desk -> server, P2-D13)

- The sign-in (client secret and refresh token) is sealed for `desk:zoho`;
  the API shows only the client ID. Setting it up needs `settings.manage`
  and a person, and is in the audit log without the secrets.
- Nothing listens for Zoho: Sentinel asks. So there is no address to
  attack, and no signature to check.
- Comments and names from Zoho are untrusted: tags are stripped, control
  characters dropped, lengths capped, and they are shown as text with
  "(Zoho Desk)" after the name, so nobody can pass for a Sentinel account.
- What devices say is escaped before it goes into a ticket.
- Someone at the desk can say what fixed a problem and close its ticket.
  They cannot acknowledge or close the problem.
- The desk's agents see the hosts, addresses and comments of every problem
  with a ticket, whatever their access in Sentinel.

### Secrets at rest and backups

- The key file sits outside the database; a database dump alone does not
  reveal credentials. The server refuses to start with a different key
  than the one the database was sealed with.
- Sentinel's own backups are encrypted and authenticated (AES-256-GCM), so
  a stolen one is useless without the backup key, and only someone with the
  key can make one that a restore accepts. The key is shown on the server's
  command line only: an administrator in the browser cannot turn a backup
  into the passwords in it.
- The [`sentinel` command](command-line.md) asks for no sign-in: whoever can start it on
  the server can read the database and its key anyway. What it changes is in the audit log.
  A password it sets is random, works once and is only printed.
- A restore only takes a file that opens with a key; the key is checked before anything of
  it reaches the database. It is made beside the database in use. Restoring and
  downloading take an administrator.
- On a server without accounts, the setup code from its log is needed before an upload
  begins. Accepted: whoever has it can fill the disk of a server that is still empty.
- File names come from Sentinel and are checked against a fixed form, so none is a path.
  `pg_dump` and `pg_restore` are the only programs it starts, without a shell and with
  fixed arguments; passwords go in their environment.
- Copies elsewhere are the encrypted files. The S3 client follows no redirects, and the
  signed address stays out of errors. S3 over plain `http` is possible for storage
  at home; the files are encrypted, the names are not.
- Whoever has both a backup and the backup key has everything. The Help
  article says to keep the key away from the server.
- The install guide backs up the key and the database separately and
  says to store the key somewhere else.

### Supply chain and build

- `cargo deny` (licenses, sources, duplicates) and `cargo audit` in CI;
  `npm audit` in CI (G3): any advisory in a package the browser loads
  fails the build, and high or critical in the build tools.
- `unsafe_code = "forbid"` across the workspace; `Cargo.lock` and
  `package-lock.json` committed; builds use `--locked` / `npm ci`.
- The image is distroless (no shell), runs as user 65532 with a
  read-only root, no capabilities and `no-new-privileges`; base images
  pinned by tag.

## G3 review results

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | Push tokens written to the request log (path) | Medium | Fixed: path redacted, unit test |
| 2 | Locked accounts answered sign-in faster than wrong passwords (tells an attacker a name exists) | Low | Fixed: dummy hash on the locked path |
| 3 | `npm audit`: Vite 5 and Vitest 3 had advisories (dev server path traversal, Vitest RCE gadgets) | Moderate, dev only | Fixed: Vite 8, Vitest 5, plugin-react 6; 0 advisories |
| 4 | No per-address limit on sign-in: one address can try many accounts (password spraying) | Low (14+ char passwords, breach check, MFA always) | Fixed in phase 2 (P2-A1): 30 failures in 10 minutes per address, then 429 (`accounts.md`) |
| 5 | A flood of sign-ins queues behind the hashing lanes and slows real sign-ins | Low | Fixed with 4: refused before any hashing |
| 6 | Root on the host can read the secret key | Accepted | Documented; a hardware or OS keystore is a "Later" idea |
| 7 | Sessions last 30 days sliding | Accepted | Idle timeout (8 h default) bounds it; admins can shorten it |
| 8 | A right password cleared the count of wrong second steps, so someone who knew the password could try codes without end | Medium | Fixed in phase 2 (P2-F1): only a right second step clears it, with a test |

## H2 review results (phase 2)

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | A website check kept its saved password or token when its address moved to another server, so someone who may edit checks could read it there | Medium | Fixed: entered again for another server, removed when the sign-in is turned off; test in `services.rs` |
| 2 | Someone with *Manage users* could add their own address to an administrator's media: read alerts of every site and acknowledge in the administrator's name | Medium | Fixed: same rule as changing the account; test in `grants.rs` |
| 3 | Someone limited to one site, with a role that edits hosts and settings, could read and restore configuration versions and compare Nagios for every site | Medium | Fixed: `require_all_sites`; test in `grants.rs` |
| 4 | No daily limit on test messages: any account could send thousands of texts at the install's cost | Low | Fixed: 30 in 24 hours per person |
| 5 | A server that repeats the `Authorization` header would put it, in base64, into the delivery log | Low | Fixed, with a test |
| 6 | "Run a script" steps | None | Not built, so nothing runs on the server. The image has no shell; a webhook does this from outside |
| 7 | Acknowledge links work without a sign-in | Accepted | Signed, once, one day, can only acknowledge, audited, can be turned off |

`npm audit`: no advisories. `cargo deny` and `cargo audit` run on every
pull request. Webhooks out, the heartbeat and the ticketing connector
(P2-D11 to D13) were read too. They use the same `Outbound`, sealing and
redaction; finding 3 also held for them and is fixed with P2-D13.

## J3 review results (phase 3)

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | A device profile could read where devices keep SNMP communities, and show them to everyone who sees the host | Medium | Fixed: refused, also for facts; test in `sentinel-profiles` |
| 2 | The SNMP tool hid communities, but not the names of the rows, which on some devices are the community; and not SNMP's users, groups and trap targets, or passwords in makers' own MIBs | Medium | Fixed, with a test |
| 3 | A MIB file with a DISPLAY-HINT that is not ASCII made each request that showed such a value fail (a panic in the parser's library) | Low, only from people with *Manage settings* | Fixed, found by the tests below |
| 4 | A device's name could hold characters that cannot be seen or that turn the text around, and so look like another's | Low | Fixed |
| 5 | v1 and v2c send the community in the clear, also to an address that someone with *Edit inventory* chose | Accepted | Documented above and in Help |

Read by hand: every endpoint of phase 3 asks for its permission, and leaves out what
is on hosts outside the person's sites.

**Nonsense.** Four tests send what no device and no file should hold: spoiled values
of seven devices through whole polls with the database (`nonsense_is_survived`), garbled
SNMP messages (`sentinel-snmp`), MIB files and zips (`sentinel-mibs`) and device profiles
(`sentinel-profiles`). They run with every pull request, each round from a number that a
failure names. `SENTINEL_NONSENSE=40 cargo test -p sentinel-server --test devices
nonsense` makes 40 times as many rounds; that was done once for all but profiles. They
are plain tests and not `cargo fuzz`, which needs a nightly compiler and does not reach
the database.

## J3 review results (phase 4, round 4A)

Scans, SSH to devices, stored configurations, text from devices on maps and lists, network
tools, outside services and Sentinel's own backups. Active Directory (H4 to H9) and
the migrator (I) are not built yet; they are reviewed with round 4B.

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | A host that a rule added got the SSH passwords of its folder within seconds. A computer that a stranger plugs in and that says it is a switch could collect them | High where rules, passwords and open network jacks come together | Fixed: such a host waits until a person asks for its first copy; test in `configs.rs` |
| 2 | Some secrets in configurations were shown to everybody who sees the host: OSPF, VRRP and NHRP keys in some forms, SHA-2 SNMPv3 users, EdgeSwitch RADIUS keys and communities, FortiGate communities below `config global`, numbered passwords, tokens, passwords in links and scripts | Medium | Fixed for about 50 forms, with a test. It counts for copies that are there already |
| 3 | The name of a section is shown in changes and alerts as the device wrote it. A line that heads others can hold a password | Low | Fixed, with a test |
| 4 | A hostile device could take hundreds of megabytes by sending nothing but line ends, and much time with long lines and traceroutes | Low | Fixed: at most 200,000 lines, 256 KiB for ping and traceroute |
| 5 | "Add several" looked at any address, also those where cloud servers keep secrets, and wrote nothing to the audit log although it sends credentials. "Add a device" had no such limit either | Low | Fixed: both refuse them, both are logged; test in `credentials.rs` |
| 6 | Names from DNS, NetBIOS, web pages, certificates and status feeds could hold characters that turn the text around, and so look like another's | Low | Fixed |
| 7 | Passwords at the first sign-in, claimed addresses, redirects of status pages, guessing with configuration rules | Accepted | Written down in the sections above |

Read by hand: the endpoints of round 4A ask for their permission and leave out what is
outside the person's sites; backups open only with their key; no file name or
address from outside becomes a path or a command.

Checked and found sound in phase 1: auth on every route, permission and scope
checks, cookie flags, CSRF layer, CSP, token storage (hashes only, shown
once), token randomness (OS RNG), key file permissions, no process
spawning, probe input limits, audit chain.

## J6 security testing, first part (2026-12-30)

Done on a test copy with made-up devices. **J6 is not finished.**

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | Over HTTPS the session and Microsoft sign-in cookies were also read under their plain name, which another server of the same domain can set | Low | Fixed; test in `api/auth.rs` |
| 2 | Tries at the second step sent at the same time were looked at before the earlier ones counted, and a sign-in in flight could lift a lock | Low | Fixed; test in `mfa.rs` |
| 3 | Someone limited to some sites, with *Manage settings*, could see and change the device Sentinel is plugged into | Low | Fixed; test in `grants.rs` |
| 4 | Text of a proposal, and the name of an app that signs in, could hold characters that cannot be seen | Low | Fixed, with tests |
| 5 | An assistant could ping any IPv6 address of the internet by itself, which can carry data out | Low | Fixed: it waits for a yes; test in `assistants.rs` |
| 6 | The addresses tools never ask were not refused when written inside an IPv6 address | Very low | Fixed, with a test |
| 7 | Passwords, and passkey answers, sent at the same time were looked at before the earlier ones counted | Low | Fixed; tests in `accounts.rs` and `passkeys.rs` |

Tested: what people who are signed out, waiting for the second step, or limited can
reach; a list of attempts at becoming administrator; the second step under repeated and
simultaneous tries; whether saved passwords come back in API answers, to an assistant,
in the audit log or in the database; which operations an assistant may use and that a
change waits for a yes; a scan of packages (Rust, web, `Dockerfile`) for known holes
and secrets; a ZAP baseline scan while signed out.

Not tested yet: the sign-in of AI apps (OAuth), Active Directory sign-in, what agents
send, requests Sentinel makes to other systems, text from devices shown in the browser,
whether a scan can be tricked into giving away a credential, restoring a harmful
backup, ZAP signed in and against the API description, the built container image.

## Before each later phase

- Phase 7 (events):
  trap/syslog listeners are unauthenticated UDP: rate limit and size cap.
- Phase 5 (agents): signed reports with a key per agent, enrollment tokens, revoke, agent data untrusted.
- Phase 8 (port actions): off by default, separate write credentials,
  fixed command templates, kill switch, full audit.
- Before production: our own security testing (phase 4 plan, J6); an outside
  penetration test is optional.
