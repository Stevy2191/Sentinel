# Rules for configurations

A rule says what a configuration must have, or must not have: no Telnet, time servers set.
Sentinel looks at every copy it makes and shows which devices break a rule.

**Tools > Config backup > Rules** lists them, with how many devices break each. Click that number to see which. The
host's **Configuration** tab shows the lines.

## The ones that are there

Sentinel comes with ten rules. They are only shown and make no problem until you
choose that. Change or delete them as you like.

An EdgeSwitch leaves out of its configuration what is as it came from Ubiquiti. No line about
Telnet means it is off, and no line about `sntp` means the time comes from Ubiquiti's time
servers. The two EdgeSwitch rules look for a line that says otherwise. Before firmware 1.7.4,
Telnet came turned on. For such a switch, change **No Telnet (EdgeSwitch)** to **must have**
`no ip telnet server enable`.

## Add a rule

1. Choose **+ Rule** and give it a name. You need **Manage settings**.
2. Choose whether the configuration **must have all of these lines** or **must not have any
   of these lines**, and enter them, one per line.
3. Choose what happens **when it does not**: only show it, or a problem.
4. Choose the systems it is for, and [host groups](host-groups.md) if it is not for all
   devices.

`*` stands for anything:

| Line | Fits |
| --- | --- |
| `ip http server` | exactly this line, not `no ip http server` |
| `transport input *telnet*` | `transport input telnet`, `transport input telnet ssh` |
| `ntp server *` | `ntp server 10.20.0.5` |

Spaces at the start do not matter, so a line fits in any section. With **The lines are
regular expressions**, a line fits when the expression is found in it: `^ntp server `.

Do not write a password in a rule: everybody who sees the page can read it.
