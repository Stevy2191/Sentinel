# Device profiles

A device profile tells Sentinel what a kind of device is and what of it can be
watched, such as the battery of a UPS or the toner of a printer. Sentinel picks
one by itself for each device it reads over SNMP. You only need this page,
**Configure > Device profiles**, for a device that Sentinel knows too little
about.

Everyone can look at profiles. Changing them takes the **Manage settings**
permission.

## What a profile offers

Click a profile to see what it reads, what Sentinel recommends, and from when on
each value is a problem. To change levels, do not copy the profile: use
[Thresholds and settings](thresholds-and-settings.md), which works for every
device at once or only for some.

## Make your own

1. Choose **+ Profile** for a new one, or open one that is close and choose
   **Copy**. Those that came with Sentinel cannot be changed.
2. Change the file. Beside it Sentinel shows what it would do: which devices get
   it, which of your hosts those are, and what it reads. A mistake is explained
   there too.
3. Check **Hidden** if you want to try it before any device gets it.
4. **Save**.
5. Choose **Try on a host** and pick one that answers over SNMP. You see what the
   profile gets from it. Nothing is saved.
6. When it is right, choose **Edit** and take the check away from **Hidden**.
   Devices get it the next time they are read.

A profile can only read. It has no commands and no place for a password.

## What is in the file

```yaml
format: 1
id: my-device
name: My device
about: What it is for.
extends: generic
match:
  - object_id: 1.3.6.1.4.1.32473.1
checks:
  room:
    name: Room temperature
    metric: temperature
    unit: C
    recommend: watch
    snmp:
      value: 1.3.6.1.4.1.32473.1.1.0
    thresholds:
      high: { warning: 30, critical: 35 }
```

| Field | What it is |
| --- | --- |
| `id` | Small letters, numbers and hyphens. It never changes |
| `extends` | The profile it builds on. It takes over all that one offers. `generic` has uptime and ports |
| `match` | Which devices get it. `object_id`: the device's sysObjectID is this or begins with it. `description`: its sysDescr contains this. `answers`: the device has a value here. Several lines: any of them |
| `checks` | What can be watched. A name with nothing after the colon takes away what the profile below has |
| `metric` | What is measured. The same metric as others use, such as `temperature`, `cpu_pct` or `memory_pct`, gets their graphs and levels |
| `recommend` | `watch`: a check, `graph`: only a graph, `offer`: people choose it themselves |
| `value` | Where to read it. A number that ends in `.0` is one value. The column of a table gives one check for each row; the name then needs `{label}` in it |
| `of` | The value becomes a percent of this one |
| `label` | The column with the name of each row |
| `states` | For a number that is a word: `{ 1: ok, 2: warning, 3: critical }` |
| `thresholds` | `high` or `low`, each with `warning` and `critical` |

The numbers are in the MIB files of the maker. With such a file you do not have to
write this by hand: [Custom SNMP checks](custom-snmp-checks.md) makes the profile. The profiles that came with
Sentinel are good examples: open one and choose **Export**.

## Share one

**Export** saves the profile as a file, **Import** reads one. Before an import is
saved you see what it would do. Look at which hosts would get it, above all when
the file is from someone else.

## Not used

A profile marked **Not used** does not work, and the page says why. Its devices
get the next one that fits. This can happen after an update of Sentinel, when a
new profile that comes with it has the same id: copy yours under another id and
delete the old one.
