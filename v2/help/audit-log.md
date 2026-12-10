# The audit log and change history

Sentinel keeps two records of what happens to it.

- **Change history:** every change to Sentinel's own configuration (a
  setting, and later hosts, folders, rules, users) with who made it, when,
  from where, and what changed: the old and new value of each field.
- **Audit log:** every change, plus sign-ins (successful and failed),
  refused actions, use of stored secrets and actions on devices.

Both are kept forever. Passwords and other secrets never appear in either:
when a password changes, the history shows that it changed, with the
values shown as `[redacted]`.

The Audit log page arrives with a later update (Admin > Audit log).

## Tamper evidence

Nobody can edit or delete an audit entry through Sentinel, and the
database itself refuses changes to the audit table. As a second guard,
every entry carries a fingerprint (a SHA-256 hash) of itself and of the
entry before it, like links in a chain. Changing, removing or slipping in
an entry breaks the chain at that point.

To check the chain, run on the Sentinel server (with the same environment
variables as the server, e.g. `docker compose exec sentinel ...`):

```
sentinel-server verify-audit-log
```

It prints either

```
audit log intact: 1523 entries, newest hash 30b68dd794fd...
```

or which entry is broken and how (missing, changed, or a rewritten entry
before it), and then exits with an error.

**Keep the newest hash somewhere else** now and then (a ticket, your SIEM,
a printout). Someone with full control of the database could rewrite the
whole end of the chain consistently; a hash you noted earlier that no
longer matches the entry at that position shows it.
