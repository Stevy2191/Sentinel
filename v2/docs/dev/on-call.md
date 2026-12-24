# On-call (developer notes, phase 3 I5 and H12)

Code: `migrations/0081_on_call.sql`, `crates/sentinel-store/src/on_call.rs`,
`crates/sentinel-server/src/on_call.rs`, `src/api/on_call.rs`,
`web/src/oncall/`, `web/src/pages/OnCall.tsx`. Tests: `whoever_is_on_call_is_told`
and `turns_keep_their_hour` in `tests/alerts.rs`. User-facing:
`v2/help/on-call.md`.

## Model

- A rotation belongs to one user group (`on_call_rotations.group_id` is the
  key), so an action's recipient is `{"kind": "on_call", "id": <group>}` and
  there is always somebody to fall back to.
- `people` is an array of account ids without a foreign key. Taking a deleted
  account out would shift everyone else's turn; instead their turn goes to
  the whole group until someone edits the rotation.
- `on_call_turns(rotation, from, to)` works out turns in local time, because
  PostgreSQL knows time zones. Nothing is stored per turn.
- `on_call_covers`: someone else for a while. `add_cover` locks the rotation
  and refuses an overlap, so at most one counts at any time. `on_call::plan`
  lays them over the turns.
- The setting `on_call.enabled` turns it all on; off by default.

## In the engine

`alerts::World` loads who is on duty once per tick (and per moment in a
replay). `World::on_call` turns the recipient into account ids: the person on
duty if one of their media is `usable` for this problem, else every member.
Severity is left out on purpose: whoever wants only worse problems chose so.
A setting that cannot be read counts as off.

When a turn changes while a problem is open, the next repeat goes to the new
person as a first message, since `told` is kept per media.

## Not built

Swap requests that the other person accepts, a message at the start of a
turn, and a calendar feed. Rotations are not part of
[earlier versions](config-versions.md); the actions that use them are.
