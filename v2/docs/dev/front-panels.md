# Front panels (developer notes, P3-H5)

Code: `web/src/panel/`, `src/api/front_panels.rs`,
`sentinel_store::front_panels`, migration 0085. Tests: `layout.test.ts`,
`tests/graphs.rs`, `web/e2e/front-panel.changes.spec.ts`. User-facing:
`v2/help/front-panels.md`.

The panel is worked out in the browser from the ports the page has anyway.
The server only keeps the layouts that someone put right.

| Request | What |
| --- | --- |
| `GET /front-panels` | Every saved layout; everyone who is signed in |
| `PUT /front-panels` | `{model, groups}`; needs `settings.manage` |
| `DELETE /front-panels?model=` | Back to Sentinel's own layout |

Models are compared without case and extra spaces, on both sides (`modelKey`).

## Where a port goes (`layout.ts`)

1. Only physical ports that are still there. With slots in the names
   (`1/0/24`), a port without one is a management port and is left out.
2. More than one unit number in the names is a stack: one panel each.
3. The lowest slot is the switch itself; the others are modules. Two ports
   that share a cage (`Gi1/1/1`, `Te1/1/1`) are drawn as the one in use.
4. Groups come from the saved layout, else the `MODELS` table, else the
   rules in `autoGroups`. Saved and known groups count only when they hold
   every port exactly once (`fitOf`), so a layout never hides a port.

## Realistic drawings

A drawing is used only when the device has exactly its ports. To add one: a
component in `drawings/`, its size in `drawings/registry.ts`, and its model
and number of ports in `DRAWN`. It is scaled to the card, and below 0.55 of
its size the simple panel is shown instead, because its numbers can no longer
be read.
