# Tags and labels

**Tags** sort hosts into fixed choices, such as Role or Criticality. Rules,
alerts, dashboards, maps and reports use them. Sentinel ships with seven
groups and fills most of them in for you. (Free `key:value` **labels** come
in a later update.)

## The built-in groups

| Group | Choices | Filled in by | What it drives |
| --- | --- | --- | --- |
| **Role** | core, distribution, access, router, firewall, wireless AP, server, hypervisor, storage, UPS, printer, camera, phone | Detection; guesses from the host name go to Needs a look | Default checks and thresholds; network map tiers |
| **Criticality** | critical, high, normal, low, test | Starts at normal; core, firewall and hypervisor start high | Alert severity, after-hours paging, problem order |
| **Environment** | production, DR, test, lab | The folder or site (production if nothing is set) | Test and lab never page; DR map; reports leave out test |
| **Site** | your sites | The host's site in Folders and sites (read only here) | Site-limited roles, site maps and reports |
| **Category** | Network, Servers, Power, Wireless, Phones, Cameras, Websites | Role | Dashboard tiles, Overview totals |
| **Owner team** | IT, Facilities, Public safety (examples) | You, per folder or per host | Who gets the alert, on-call, ticket queue |
| **Patch group** | Group A (Tue night), Group B (Sat), Never automatic | You; servers and hypervisors start in Group A | Recurring downtimes while patching |

Coming in the next update: renaming built-in groups and choices, adding
choices, hiding groups you do not use, **Reset built-ins to defaults**, and
groups of your own (such as Department: Finance, Courts, Library).
Built-ins will never be deletable, because rules use them.

## Where a host's tag comes from

For each group, the first of these that is set wins:

1. **The host:** set on the host by a person.
2. **A folder:** set on the nearest folder above the host. Set Environment
   once on a site or folder and every host below it follows.
3. **Automatic:** filled in by Sentinel (Category, Criticality and Patch
   group from Role).
4. **Default:** the group's default (normal, production).

The host page shows each tag and where it came from. Clearing a host's own
tag lets the folder or automatic value apply again.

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
