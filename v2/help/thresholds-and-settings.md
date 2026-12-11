# Thresholds and settings (rules)

**Configure > Thresholds and settings** changes settings for many hosts at
once, by folder, tag, label, host group or name, without editing each
host. Each topic (for example **Intervals and attempts**) is a **rule
set**: a list of rules, tried from the top.

## How a value is chosen

A setting comes from the first of these that has it:

**host > rule > folder (nearest first) > device profile > global default**

Within a rule set, for each setting **the first matching rule that sets it
wins**. A rule lower down can still give a setting the rules above it
leave out. Drag rules to change the order.

The host page's **Rule explain** shows, for every rule set, whether each
rule matched the host and why not ("Tag Site does not match", "Turned
off", "Expired"), what each rule gave it, and where every value came from.

## Which hosts a rule matches

| Condition | Matches |
| --- | --- |
| **Folder** | Hosts in the folder, with or without its subfolders |
| **Tag** | Hosts whose tag (such as *Role* or *Site*) is that choice |
| **Label** | Hosts with the label, or with that label value |
| **Host group** | Hosts in the [host group](host-groups.md) |
| **Host name** | Hosts whose name matches a pattern (a regular expression, any case), such as `^core-sw-` |

As with host groups, conditions on the same thing are alternatives (folder
HQ *or* folder Annex), and different things must all match (folder HQ
*and* tag Role core). A rule with no conditions matches every host.

## Turning rules off and expiring them

- **Turn off** a rule to keep it without it applying.
- Give a rule an **expiry** for a temporary change (for example a looser
  setting while a bad cable waits for a fix). After that time it stops
  applying and is shown as expired; delete it or move the date.
- A **note** says why the rule exists; the list shows it.

## Rule sets so far

| Rule set | Settings |
| --- | --- |
| Intervals and attempts | Check interval, retry interval, attempts before alerting |
| Agent reporting | Agent report interval |
| Time zone | Time zone |
| Device web page | The link to a device's own web page (see [Folders and sites](folders-and-sites.md#device-web-page)) |

Threshold rule sets (interfaces, CPU and memory, file systems and more)
arrive with the checks they belong to.

## Who can change rules

Everyone can read rules and Rule explain. Changing them needs **Edit
inventory** everywhere and access to every site, because one rule can
reach any host (see [Users, roles and sites](users-and-roles.md)). A
folder, tag choice or host group that a rule uses cannot be deleted;
change the rule first. Every change is in the [audit log](audit-log.md).
