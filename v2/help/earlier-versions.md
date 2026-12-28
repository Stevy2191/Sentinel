# Earlier versions

Sentinel saves the configuration a few seconds after every change. When
something was changed by mistake, **Admin > Earlier versions** takes you
back. Only administrators see this page.

## What is in a version

- Folders and sites, with their settings and tags
- Thresholds and settings (rules)
- Tag groups and their choices
- Host groups
- Credentials: their names and where they may be used, not their passwords
- Time periods
- Alert channels, alert messages and alert actions

These are not in it: hosts and their services, people and what they may do,
server settings, dashboards, [webhooks](webhooks.md),
[Zoho Desk](zoho-desk.md) and
[your own articles](your-own-articles.md).
Going back never deletes a host.

Changes made within a few seconds of each other are one version.

## Go back

1. Open **Admin > Earlier versions**. The newest version is at the top,
   with who changed what.
2. Press **Look** on the version you want. Sentinel tries it out and shows
   everything that would change. Nothing has changed yet.
3. Press **Go back to this version** and confirm with your second step.

Going back makes a new version too, so you can undo it the same way. Each
change it makes is in the [audit log](audit-log.md).

## What stays as it is

Some things cannot go back. Sentinel lists them with the reason, and does
the rest:

- A deleted credential does not come back, since its passwords are not kept.
  One added since then stays.
- A folder made since then stays while hosts are in it.
- A deleted channel whose address or token was a secret does not come back.
  Secrets are never saved in versions, so add the channel again.
- A channel whose server was changed needs its token entered again.
- A rule or action that needs a deleted host group, user group or person
  stays out until you make it again.

A tag group that goes away takes its tags on hosts with it. A channel that
goes away takes the addresses people entered for it.

## Download a version

**Download** gives a file with the whole configuration in it, without
secrets. Everything in it is called by its name, so you can read it or
compare two of them. To take the configuration to another Sentinel, see
[Export and import the configuration](import-export.md).

## How long versions are kept

A year. The newest 50 stay longer.
