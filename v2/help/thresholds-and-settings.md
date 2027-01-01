# Thresholds and settings (rules)

**Configure > Thresholds and settings** changes settings for many hosts at
once, by folder, tag, label, host group or name, without editing each
host. Each topic (for example **Intervals and attempts**) is a **rule
set**: a list of rules, tried from the top. Rule sets are on the left,
the chosen one's rules on the right. **Find a rule or setting** looks
through all of them.

## Add a rule

1. Choose the rule set and then **+ Rule**.
2. Under **Applies to**, choose **+ Condition** for each folder, tag or
   label it should match. Without one, the rule matches every host.
3. Under **Gives them**, fill in the settings it changes. A setting left
   empty is one the rule says nothing about.
4. Write a **note** that says why, and press **Review**. Sentinel shows
   which hosts get other settings; press **Activate** to make it so, or
   [keep it for later](pending-changes.md). The list then
   shows how many hosts it matches.

New rules go at the end. Use the arrows on a rule to move it up or down.

## How a value is chosen

A setting comes from the first of these that has it:

**host > rule > folder (nearest first) > device profile > global default**

A value of a device can also have levels on the service itself, and those
come before all of these.

Within a rule set, for each setting **the first matching rule that sets it
wins**. A rule lower down can still give a setting the rules above it
leave out.

The host page's **Rule explain** shows, for every rule set, whether each
rule matched the host and why not ("Tag Site does not match", "Turned
off", "Expired"), what each rule gave it, and where every value came from.

## Which hosts a rule matches

| Condition | Matches |
| --- | --- |
| **Folder** | Hosts in the site or folder you pick, with or without its subfolders |
| **Tag** | Hosts whose tag (such as *Role* or *Site*) is that choice |
| **Label** | Hosts with the label, or with that label value |
| **Host group** | Hosts in the [host group](host-groups.md) (offered once there is one) |
| **Host name** (under Advanced) | Hosts whose name matches a pattern (a regular expression, any case), such as `^core-sw-` |
| **Check name** (under Advanced) | Only these checks of the hosts, such as `^Storage /var` |
| **Type of check** (under Advanced) | Only checks of these types, such as Website |

The last two are there for intervals and for warning levels. A device that is
read over SNMP is asked for everything at once, as often as its **SNMP answers**
check says.

As with host groups, conditions on the same thing are alternatives (folder
HQ *or* folder Annex), and different things must all match (folder HQ
*and* tag Role core). A rule with no conditions matches every host.

## Warning levels of devices

**Processor, memory, storage and sensors** says from when on a value that is
read over SNMP is a problem. Sentinel comes with levels that suit most
devices, so there is nothing to do until one is too loud or too quiet.

- **Warning at** and **Critical at** count from that value on. Temperature and
  humidity can also be too low.
- **Only after (minutes)** waits: a processor that is busy for a moment is no
  problem.
- **Never a problem** keeps measuring and tells nobody. Use it for a disk that
  is always full, with its name under **Check name matches**.

To change one check only, open the service and choose **Edit**. Its page shows
the levels it is judged by and where they come from.

### Problems a fixed level does not see

- **A disk that fills up.** Storage is also a problem when it will be full
  within a week at the pace of the last days, and critical within two days.
  It needs two days of measurements first. One large copy does not count as a
  pace. Set other days in the levels of **Storage**, or 0 for never.
- **A value far from what it was.** Under **More levels**, port traffic, the
  processor, temperature, power draw and UPS load can be compared with what is
  usual at this hour of the week, or with the hour before. "Port traffic,
  warning when it falls by 50 %" finds a link that is up while the traffic has
  gone elsewhere. The usual needs two weeks of measurements. After a day it is
  how things are now, and the problem closes.
- **A value that hovers around its level.** **OK again at** keeps the problem
  open until the value is clearly better, instead of a new one each time.

## Ports of network devices

Sentinel finds out what each port is for from what is connected to it. Uplinks,
links to other switches and routers, and ports to the internet get a check by
themselves within five minutes, so there is nothing to set up. The check is
called **Interface** and the name of the port, with the port's description on the
device behind it: **Interface 0/26 (Kitchen camera)**. It follows the description when
that changes, unless you gave the check a name yourself. It is a problem when the port:

| What | Severity |
| --- | --- |
| Is down | Critical |
| Went up or down 3 times or more in 10 minutes | Warning |
| Runs slower than usual, or at half duplex | Warning |
| Is a bundle of ports and not all of them are up | Warning |
| Is 80 % full or more for 10 minutes | Warning |
| Has 1 error a second or more for 5 minutes | Warning |
| Gets 0.1 damaged packets a second or more, for most of an hour | Warning |
| Drops 0.1 % of its packets or more, for most of an hour | Warning |
| Has an optic that gets too little light (see [The page of a port](ports.md#optic)) | Warning |

A port that someone shut down on the device is fine.

**Links that lose a little all the time** are why the two about most of an hour
are there. File copies and calls are slow over such a link, though it is up and
far from full. "Most" is 35 minutes of the last 60, so a short burst is not a
problem, and neither is a nightly backup of 20 minutes.

- **Damaged packets** come from a bad cable, optic or connector, or from the port
  at the other end.
- **Dropped packets** are those the port could not send in time. Often traffic
  comes in over a faster port, such as 10 Gbit/s, and goes out over a slower one:
  it arrives in bursts that do not fit, even when the average is low. A faster
  link or a bundle solves it. While a port is as full as its level for **Port
  traffic**, drops are left out: that it is full is the problem then.
- When you set **Port errors** or **Port discards** in a rule, on a folder, host or
  service, that is the last word: the default for most of an hour no longer applies
  there. You can set **Port errors, most of an hour** and **Port discards, most of
  an hour** as well.

- **Ports that are watched** says for which ports checks are added. Add *Server*
  there to hear about those too.
- **Ports: traffic, errors and discards** changes the levels. Under **Only ports
  for** a rule can be about uplinks only.
- To stop watching a port, delete its service. It does not come back by itself.

## Turning rules off and expiring them

Both are under **Advanced** when you edit a rule.

- Turn a rule **off** to keep it without it applying.
- Fill in **Stops applying** for a temporary change (for example a looser
  setting while a bad cable waits for a fix). After that time it stops
  applying and is shown as expired; delete it or move the date.

## Rule sets so far

| Rule set | Settings |
| --- | --- |
| Intervals and attempts | Check every, check again after, tries before it is a problem |
| Processor, memory, storage and sensors | From when on a value of a device is a problem |
| UPSes: battery and load | From when on charge, minutes left and load are a problem (see [UPSes](ups.md)) |
| Printers: toner and other supplies | From when on too little is left (see [Printers](printers.md)) |
| Ports: traffic, errors and discards | From when on a port is too full, or loses too many packets |
| Ports that are watched | Which ports get a check by themselves |
| Agent reporting | Agent reports every |
| Time zone | Time zone |
| Device web page | The link to a device's own web page (see [Folders and sites](folders-and-sites.md#device-web-page)) |
| Runbook | The article problems link to (see [Your own articles](your-own-articles.md)) |
| SNMP | [Credentials](credentials.md) to try, and the port |

## Who can change rules

Everyone can read rules and Rule explain. Changing them needs **Edit
inventory** everywhere and access to every site, because one rule can
reach any host (see [Users, roles and sites](users-and-roles.md)). A
folder, tag choice or host group that a rule uses cannot be deleted;
change the rule first. Every change is in the [audit log](audit-log.md).
