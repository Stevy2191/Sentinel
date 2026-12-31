# Add several hosts

When you have a list of devices, you can add them all at once. Go to
**Monitor > Hosts > Add host** and choose **Several (paste or CSV)**.

1. **Your list:** type or paste it, or upload a file.
2. Choose the **site** and **folder** for hosts whose site is not known.
3. Choose **Look at them**. Sentinel looks at each device and asks it what it is.
   Nothing is saved yet.
4. **Check the groups.** Devices that are alike are in one group, and one box
   turns a check on or off for all of them. **Show** lists the hosts of a group,
   where you can change a name, open one host, or leave it out.
5. Choose **Add hosts**. Sentinel first tries out all of them. If one cannot be
   added, such as one whose name is taken, nothing is added and you see which one
   and why.

## What the list can look like

One host on each line:

```
10.20.40.14
annex-acc-06
10.20.41.0/28
app-07.example.org
```

An address, a name, a web address, or a small range of up to 256 addresses. For
a larger range, use a [scan](discovery.md).

Or a table from a spreadsheet, saved as CSV:

```
name,address,site,labels
core-sw-01,10.20.0.2,HQ,role:core rack:B2
srv-01,srv-01.example.org,HQ,
```

- **address** can be a DNS name.
- **site** is the name of a site or folder that exists. When it is empty, the
  site whose networks have the address is used.
- **labels** are written `key:value`, with a space between them.

The columns can be in any order, and others are ignored. **Download template**
gives you a file to fill in. The CSV file that the [Hosts](hosts.md) page exports
can be read too. A list can have up to 500 hosts, and lines that start with `#`
are left out.

## Need a look

These are not added unless you do something about them.

| What it says | What you can do |
| --- | --- |
| The name was not found | Type its address and choose **Look** |
| Nothing answers at this address | **Add with ping only**, for a device that is off right now |
| A line has a mistake | Correct the list and choose **Look again** |

Devices that answer but say nothing over SNMP are in a group of their own. If
they need another [credential](credentials.md), choose it below the group.

Hosts that Sentinel monitors already are left out.

## Permission

You need the **Edit hosts** permission. For scripts:
`/api/v2/hosts/several`, see [the API](api.md).
