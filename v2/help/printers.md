# Printers

Add a printer or copier by its address: **Monitor > Hosts > Add host > Printer**. It
needs SNMP turned on, which most printers have from the start, and Sentinel a
[credential](credentials.md) for it. Sentinel then offers what the printer tells,
with the useful things chosen already. This works with any brand that follows the
standard for printers, such as Brother, HP and Kyocera.

| Check | A problem when |
| --- | --- |
| **Printer** | Something stops it: a paper jam, an open door, no paper, no toner, a full output tray, or it asks for service. A warning for smaller things, such as an empty tray |
| **Black toner**, **Drum**, **Fuser** and the like | 10 % or less is left, critical at 3 % |
| **Room for waste toner** | The box for waste toner is nearly full |

**Pages printed** is kept as a graph.

## Supplies without a percent

Some printers only tell that there is some left. Sentinel then shows **Some left**,
and it becomes a problem when the printer says **Empty**. For Brother printers
Sentinel reads the percent from Brother's own list. Cartridges from another maker
often tell nothing; those are offered but not chosen.

## Replace a cartridge

Nothing to do in Sentinel. The check keeps its name, and the problem closes by
itself when the printer sees the new one.

## Change when it is a problem

Under **Configure > Thresholds and settings**, the rule set **Printers: toner and
other supplies** has the levels. For one supply only, open its check and choose
**Edit**. See [Thresholds and settings](thresholds-and-settings.md).

A printer that is turned off at night becomes a problem each night. Plan a repeating
[downtime](downtime.md) for it.
