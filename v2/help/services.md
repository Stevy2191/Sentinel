# Services: the checks on a host

A **service** is one thing Sentinel checks on a host: a ping, a TCP port,
a website, a certificate, a DNS name, and soon a domain's expiry or a
heartbeat. A host's own
up/down check (its **Host check** setting) is separate and always there.

## Adding a service

On the host’s page press **Add service** and pick:

- a **name**, unique on that host (for example `SMTP` or `Web (HTTPS)`);
- a **kind** (ping, port, ...), which cannot be changed later: add a new
  service instead;
- its **settings**, which depend on the kind. Leave them empty to take the
  defaults. Each kind's settings are explained in its own article, for
  example [Ping and port checks](ping-and-port-checks.md),
  [Website checks](website-checks.md),
  [Certificate checks](certificate-checks.md),
  [DNS checks](dns-checks.md), [Domain expiry](domain-expiry.md),
  [Push checks](push-checks.md) and
  [single SNMP values](snmp-values.md).

Settings are checked when you save: a wrong value is pointed out field by
field, and nothing is saved until all are right.

Some checks also hold **secrets**, such as the password a website check
signs in with. Secrets are encrypted when you save them and never shown
again: the service only says which ones are set. See
[Website checks](website-checks.md#signing-in).

A new service shows as **Pending** until its first check, which runs within
about a minute and then on the host's schedule (see
[How checks are scheduled](check-scheduling.md)).

## Renaming and changing settings

Renaming a service keeps its history: results, problems and graphs move to
the new name. New settings apply from the next check.

## Pausing, disabling and removing

- **Pause** (for example during maintenance) or **disable** a service: it
  is no longer checked, its open problems close with a note saying why, and
  it shows as Pending once it is enabled again.
- **Remove** a service: its open problems close ("Service removed") and its
  graphs go. Closed problems stay in the host's history.

Pausing or disabling the whole host does the same for all of its services.

## Who can do what

Everyone who can see a host sees its services. Adding, editing, pausing and
removing them needs the **Edit inventory** permission for that host. Every
change is recorded in the change history and the audit log.
