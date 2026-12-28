# Sentinel 2: the code

The Rust server and agent, and the web UI in React and TypeScript. To install Sentinel,
see the [README of the repository](../README.md).

| Path | What |
| --- | --- |
| `crates/sentinel-server` | The central server |
| `crates/sentinel-agent` | The agent for Linux and Windows servers |
| `crates/` (the others) | One job each, such as SNMP, probes, alert channels and backups. [CLAUDE.md](CLAUDE.md#layout) lists them |
| `web/` | The web UI |
| `migrations/` | The database |
| `help/` | The Help articles, also shown in Sentinel |
| `deploy/` | The setup script and the Docker Compose file |
| `docs/` | The plan, the feature list, page designs and [developer notes](docs/dev/README.md) |

## Look around

`./scripts/demo.sh` starts a server with made-up data on http://127.0.0.1:3199. It needs
Docker and a built web UI (`cd web && npm ci && npm run build`). Never run npm as root.

## Checks

```
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked                  # database tests skip without a database
./scripts/test-db.sh                 # all tests, with a throwaway database (Docker)
```

Those of the web UI are in [docs/dev/web.md](docs/dev/web.md#checks), and the rules for
contributors in [CLAUDE.md](CLAUDE.md).
