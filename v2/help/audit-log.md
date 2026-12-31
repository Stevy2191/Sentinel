# The audit log and change history

Sentinel keeps two records of what happens to it.

- **Change history:** every change to Sentinel's own configuration (a
  setting, host, folder, rule, user and so on) with who made it, when,
  from where, and what changed: the old and new value of each field.
- **Audit log:** every change, plus sign-ins (successful and failed),
  refused actions, use of stored secrets and actions on devices.

Both are kept forever. Passwords and other secrets never appear in either:
when a password changes, the history shows that it changed, with the
values left out (`[redacted]` in an export).

## Reading it

**Admin > Audit log** shows both together, newest first. It takes the
permission "Audit log: view", held at every site: the log is about the
whole of Sentinel, so an account limited to some sites cannot open it.

- **Search** finds names, actions, objects and addresses, such as
  `core-sw-01` or `10.20.4.17`.
- **About** narrows it to sign-ins, users and roles, hosts and services,
  folders, rules and tags, or Sentinel itself.
- **Result: failed or refused** shows wrong passwords, lockouts and actions
  someone was not allowed to do.
- **When** starts at the last 7 days. Choose "everything" for the rest.
- Click a heading, such as **Who**, to sort by it.

**Detail** says what happened in a few words: a setting's new value, the
folder a host moved to, or why a sign-in failed. "Password accepted, second
step next" means the password was right and Sentinel then asked for the
passkey or code; "Second step passed" follows when that was right too.
Folders, roles and tags show the name they had at the time, even if they
were renamed or deleted since.

The table shows up to three lines of a long detail. Click an action for the
whole entry, with every field that changed, before and after. In a narrow
window, who and from where are under the time, and the detail is under the
object. **Export CSV** downloads what the filters match (the newest
100,000 entries at most) exactly as recorded, with ids; the download is
recorded too.

A host's own changes are also on its page, under History.

## Tamper evidence

Nobody can edit or delete an audit entry through Sentinel, and the
database itself refuses changes to the audit table. As a second guard,
every entry carries a fingerprint (a SHA-256 hash) of itself and of the
entry before it, like links in a chain. Changing, removing or slipping in
an entry breaks the chain at that point.

**Check the log** on the Audit log page goes through the whole chain and
says whether it is intact. The same check runs from the command line, for
example from a scheduled job (with the same environment variables as the
server, e.g. `docker compose exec sentinel ...`):

```
sentinel verify-audit-log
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
