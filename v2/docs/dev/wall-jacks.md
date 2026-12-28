# Wall jacks (developer notes, P4-F2)

Which switch port is patched to which jack in which room. People import a list or
write one down; no device tells it. For those without Rackpath: its connector (phase 7)
will fill the same table.

| Part | Where |
| --- | --- |
| Table | `wall_jacks` (migration 0153): one row for a port, deleted with it |
| Reading a list, finding the port | `connections::jacks` (no database) |
| Database | `store::jacks` |
| Answers | `api::jacks`: `GET`, `POST /wall-jacks`, `POST /wall-jacks/read`, `PUT /wall-jacks/{port}` |
| In Find a device | `api::find`: `place.jack`, `been[].jack`, `jacks` |
| Page | `web/src/pages/WallJacks.tsx`, `web/src/jacks/`, and a line on the page of a port |

Tests: `tests/wall_jacks.rs`, `web/e2e/wall-jacks*.spec.ts`, and those beside the code.

## Which port is meant

People write ports in many ways. `Ports::find` tries, in this order:

1. The name or the long name, as the switch says it.
2. The same numbers with a shorter or longer word: `Gi1/0/9` is
   `GigabitEthernet1/0/9`. Without a word, or with `port`, any word fits.
3. A number alone is the last number of a name: `9` is `0/9`.

Each step counts only when one port alone fits. Otherwise the line is refused and the
person sees why. The answer of `read` has the port as the switch calls it, so a person
sees which one was found before anything is saved.

Only physical ports count, not VLAN interfaces or bundles.

## Saving

`POST /wall-jacks` reads the text again, because switches can change between looking and
saving. Lines that cannot be used are left out. `complete` also forgets the jacks of the
switches in the list that it does not have; a port with an empty room and jack counts as
not there. One import is one line in the audit log, with the numbers only.

## Who sees what

A jack belongs to the folder of its switch. To import, a person needs *Change hosts*
everywhere; a switch that they may not see does not exist for them. One port can be
changed by whoever may change its switch.

Past places in Find a device show the jack that the port is patched to **now**: how it was
patched then is not kept.
