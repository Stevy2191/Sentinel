# Custom SNMP checks

Most devices need nothing from this page: Sentinel knows what to read from them.
Use **Configure > Custom SNMP checks** when a device has something worth watching
that Sentinel does not offer, and its maker has a MIB file for it. A MIB file says
what the numbers of a device mean.

For one value whose number you know, on one host, a
[single SNMP value](snmp-values.md) is quicker.

You need the **Manage settings** permission, and **Edit inventory** for the hosts
that get the checks. The device has to be
[read over SNMP](add-a-device.md) already.

## Make checks

1. **Add the vendor's MIB.** Download it from the maker's support pages and drop it
   on the page. A zip with many files is fine. If Sentinel says that it needs another
   file, add that one too, or some of its values have no place.
2. **Pick a device** that has these values, and the MIB, and choose **Ask what it
   answers**. Sentinel asks the device for everything in the MIB. This only reads.
3. **Check what to monitor.** The useful values come first and are checked already.
4. Look at **Alert when**. Click it to set limits for a number, or to say what each
   word means. A yellow line is a word that Sentinel does not know: it asks you
   instead of guessing.
   A value that the device's profile offers already has no box: watch it on the host's
   own page.
5. **Try on one device first** shows what the checks would say now. Nothing is saved.
6. **Start monitoring** lists the hosts with a device of the same model. Take the
   check away from those that should not get it, and choose **Start**.

The checks are saved in a [device profile](device-profiles.md). A device of the same
model that you add later is offered them too.

A host that does not answer at that moment is marked. When it is back, choose
**Watch more** on its page: the new values are offered there.

## What the columns mean

| Column | What it is |
| --- | --- |
| **Monitor** | The value becomes a service, with alerts |
| **Now** | What the device just said. A table has a value for each row, and gets a service for each |
| **Alert when** | From when on it is a problem. Without a limit it is measured and nobody is told |
| **Graph** | Draws the number without a service. What is monitored always has a graph |

A value that only counts up, such as a number of packets, cannot be a check: there
is nothing to compare it with.

**Traps in this MIB** lists the messages that a device can send by itself. Sentinel
does not receive them yet.

## Your MIB files

The number of files in the first box opens the list. **Problems** shows which lines
could not be read. When you delete a file, the checks made with it go on.

## The full tree

**Advanced: browse the full tree** shows everything that the MIB files name. Search
for a name or a number, or open the tree step by step.

To see what a device says, pick it under **Test against a host**:

- **Get** asks for one value. It is gray for a column of a table, which has a value
  for each row.
- **Walk subtree** asks for everything below the chosen place, 2,000 values at most.

This takes the **Use tools** permission. Places where devices keep passwords are not
shown. **Monitor this** takes you to the checks page with the device, the MIB and
the value filled in.
