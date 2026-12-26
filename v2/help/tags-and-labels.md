# Tags and labels

**Tags** sort hosts into fixed choices, such as Role or Criticality. Rules,
alerts, dashboards, maps and reports use them. Sentinel ships with seven
groups and fills most of them in for you. **Labels** are free `key:value`
pairs, such as `app:dns` or `rack:B2`, for anything the groups do not
cover. **Configure > Tags and labels** shows both. For facts such as an asset
tag or the end of a warranty, use [custom fields](custom-fields.md).

## Tag or label?

| | Tag | Label |
| --- | --- | --- |
| **What it is** | One choice from a fixed list, such as Criticality: high | Anything you type, such as `rack:B2` |
| **Who fills it in** | Sentinel, a folder or you | You; later also Sentinel, for facts it detects |
| **Alerts, downtimes, ticket rules** | Yes | Only through a [host group](host-groups.md) |
| **Thresholds and settings, host groups** | Yes | Yes |
| **Finding hosts** | The **Tags** filter on the Hosts page | The search box on the Hosts page |

**Use a tag** when something should happen because of it, such as who is
told or which ticket category is filled in. **Use a label** for a detail you
want to remember or find again. If alerts should follow a label after all,
make a host group that matches it.

To set them, open the host, choose **Settings**, and then **Change** beside
**Tags and labels**. To change many hosts at once, use
[Bulk edit](bulk-edit-and-clone.md).

## The built-in groups

| Group | Choices | Filled in by | What it drives |
| --- | --- | --- | --- |
| **Role** | core, distribution, access, router, firewall, wireless AP, server, hypervisor, storage, UPS, printer, camera, phone | Detection; guesses from the host name go to Needs a look | Default checks and thresholds; network map tiers |
| **Criticality** | critical, high, normal, low, test | Starts at normal; core, firewall and hypervisor start high | Alert severity, after-hours paging, problem order |
| **Environment** | production, DR, test, lab | The folder or site (production if nothing is set) | Test and lab never page; DR map; reports leave out test |
| **Site** | your sites | The host's site in Folders and sites (read only here) | Site-limited roles, site maps and reports |
| **Category** | Network, Servers, Hypervisors, Power, Wireless, Phones, Cameras, Websites | Role | Dashboard tiles, Overview totals |
| **Owner team** | IT, Facilities, Public safety (examples) | You, per folder or per host | Who gets the alert, on-call, ticket queue |
| **Patch group** | Group A (Tue night), Group B (Sat), Never automatic | You; servers and hypervisors start in Group A | Recurring downtimes while patching |

Choose **Edit** beside a group to change it. You can rename built-in groups
and choices, put them in another order, add choices, and hide a group
you do not use. Built-ins cannot be deleted, because rules use them.
**Reset built-ins to defaults** puts their names, order and choices back
and shows hidden ones again; choices you added and your own groups stay.

## Your own groups

**+ Your own group** adds a group with any choices, such as Department:
Finance, Courts, Library. A choice that is still set on hosts or folders
cannot be removed; change those first. **Edit** and then **Delete** removes
a whole group of yours, with its tags. Names cannot start with `~`. Making
and changing groups needs the **Manage settings** permission.

## Where a host's tag comes from

For each group, the first of these that is set wins:

1. **The host:** set on the host by a person.
2. **A folder:** set on the nearest folder above the host. Set Environment
   once on a site or folder and every host below it follows.
3. **Automatic:** filled in by Sentinel (Category, Criticality and Patch
   group from Role).
4. **Default:** the group's default (normal, production).

The host page shows each tag. Rest the pointer on one to see where it came
from. Clearing a host's own tag lets the folder or automatic value apply again.

## Needs a look

When Sentinel is not sure, it does not set the tag. It puts the guess in
**Needs a look** instead, with the reason:

- **Role from the name only,** such as `core` for `core-sw-01`, when
  nothing better is known.
- **Environment from the name,** such as `test` for `vm-test-app01`, when
  the folder says otherwise.

**Accept** makes the guess the host's own tag; **Accept all** takes every
guess on the list. **Dismiss** removes a guess, and Sentinel does not make
it again. Accepting and dismissing need the **Edit inventory** permission.
People limited to some sites see only their hosts' guesses.

## Labels

The **Labels** list shows every key in use with its values and how many
hosts have it; choose the number to see those hosts.

Set labels on a host's page. A key is letters, digits, `_`, `.` or `-` (it
is saved in lowercase); a value is up to 128 characters. A host has one
value per key and up to 50 labels of your own. Setting labels needs the
**Edit inventory** permission.

**Automatic labels** are facts Sentinel detects, and you cannot edit them:

| Label | Set when |
| --- | --- |
| `vendor:*` | Detected from sysObjectID or the agent |
| `os:*` | Detected OS and version family |
| `model:*` | ENTITY-MIB or the agent's hardware info |
| `virtual:yes` | The agent sees a hypervisor |
| `poe:yes` | A PoE budget is found |

They fill in as network and server monitoring detect them. If you set a
label by hand and Sentinel later detects the same key, the detected value
replaces yours.
