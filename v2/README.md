# Sentinel 2

Rust server and agent, React/TypeScript web UI. Built in the phases of the
Sentinel 2 plan; this is phase 0 (groundwork).

| Path | What |
| --- | --- |
| `crates/sentinel-core` | Types shared by server and agent (the wire format) |
| `crates/sentinel-server` | Central server (axum). Phase 0: `/health` only |
| `crates/sentinel-agent` | Host agent for Linux and Windows. Phase 0: stub |
| `web/` | Web UI and its UI kit (`web/src/ui`): Button, Modal, Table, Tabs, Toast, form fields; dark (default) and light themes |
| `spikes/` | Phase 0 protocol spikes and findings (`spikes/README.md`) |

```
cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test
cd web && npm ci && npm run build && npm run lint   # never as root
```

UI kit rules: colors only through the theme tokens in
`web/src/theme/theme.css` (no raw hex in components); component files export
components only; list tables fill the page height; US spelling.
