# Review changes before they go live

A rule or a bulk edit can change many hosts at once. Sentinel shows what it
does first, and you decide when it goes live. Several changes can wait and
go live together.

## Review and activate

1. Change a rule under **Thresholds and settings** and press **Review**. For
   a bulk edit, press **Later, with other changes** after the preview.
2. **Review changes** lists every change that waits: who left it, what it
   does, and which hosts get other settings. Nothing has changed yet.
3. Clear the box of a change that should wait longer.
4. Press **Activate**. All picked changes go live at once, or none of them
   if one cannot be done.

**Keep for later** closes the window. The changes keep waiting, and
**changes wait** at the top of every page opens it again. **Discard**
throws a change away.

If something else was changed since you looked, Sentinel shows the changes
again before you can activate them.

## Who can activate

Everyone who could make the change directly. You see your own changes and
those you may activate. A script with an API token can leave a change but
not activate one. A change that a script left, or one of an alert channel,
asks for your second step.

Each change is in the [audit log](audit-log.md) under the name of whoever
activated it, next to an entry that says who left it.

## Review every change

For a second pair of eyes on everything, turn on **Review every change**
under **Admin > Settings**. Then changes of folders and sites, rules, tags,
host groups, time periods and alerting all wait until somebody activates
them. It is off by default.

These still happen directly:

- Adding, changing and deleting a single host or its services
- People, roles and server settings
- An [import from Nagios](moving-from-nagios.md) and
  [going back to an earlier version](earlier-versions.md), which show what
  they do first anyway

A change that is live can be undone with
[Earlier versions](earlier-versions.md). A bulk edit of hosts cannot: undo
it with another bulk edit.
