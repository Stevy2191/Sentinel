# Wall jacks

Tell Sentinel which switch port goes to which wall jack, and
[Find a device](find-a-device.md) says the room and the jack, not only the port.

## Import your patch list

1. Open **Tools > Find a device > Wall jacks** and press **Import**.
2. Paste the list, or choose a CSV file. It needs the columns **switch**, **port**,
   **room** and **jack**, and the first line names them. Other columns do not matter.
   **Download template** gives an example.
3. Press **Next**. You see what is new, what changes, and lines that cannot be used.
   Nothing is saved yet.
4. Press **Save**.

| Column | What it can be |
| --- | --- |
| **switch** | Its name in Sentinel, with or without the domain, or its address |
| **port** | As the switch calls it (`0/9`, `Gi1/0/9`, `GigabitEthernet1/0/9`), or only the number when one port alone has it |
| **room** | Anything: `Room 214`, `Lobby` |
| **jack** | What is written on the wall: `2B-17` |

A line needs a room or a jack. Ports with neither are left out, so a list with free
ports in it is fine.

## Import it again

Lines that are in the list are written over. When your list has every jack of a switch,
tick **Delete the jacks that the list does not have**: Sentinel then forgets those that
are no longer patched. Switches that are not in the list stay as they are.

## Change one

Press **Edit** in the list, or on the page of a port. **Delete** forgets the jack.

## Find a jack

Type a room or a jack in **Find a device**: you see its switch port and what is plugged
in there now.

## When a line cannot be used

| It says | What to do |
| --- | --- |
| There is no host … in Sentinel | Add the switch, or write its name as in Sentinel |
| Sentinel does not know the ports of … | The switch needs [SNMP](add-a-device.md), so its ports are known |
| This switch has no port … | Look at **Interfaces** on the page of the switch for the names |
| More than one port could be … | Write the whole name, such as `Gi1/0/9` |
