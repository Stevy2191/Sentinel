# The sentinel command

Some things are done on the server itself, for example when nobody can sign
in. With Docker Compose, run the command in the folder with `compose.yaml`:

```
docker compose exec sentinel sentinel help
```

The first `sentinel` is the container, the second the command. Whoever can
run it has full access to Sentinel, so it asks for no password. What it
changes is in the [audit log](audit-log.md), under the name **command line**.

## Somebody cannot sign in

```
docker compose exec sentinel sentinel reset-user alex
```

This prints a new password for the account `alex`, ends a lockout and signs
the account out everywhere. The next sign-in asks for a password of their own.

| Add | When |
| --- | --- |
| `--second-step` | They also lost their authenticator app or passkey. The next sign-in sets up a new one |
| `--only-second-step` | Only that is lost; the password stays. Also for people who sign in with Microsoft |
| `--turn-on` | The account was turned off |

Another administrator can do the same in **Admin > Users and roles**.

## Hosts out and in

`export` writes every host that has an address or a DNS name to a CSV file,
with its site and its own labels:

```
docker compose exec -T sentinel sentinel export > hosts.csv
```

`import` adds the hosts of such a file that are not here yet:

```
docker compose exec -T sentinel sentinel import - < hosts.csv
docker compose exec -T sentinel sentinel import - --yes < hosts.csv
```

The first line only says what would happen; with `--yes` it does it. Hosts
that are here already stay as they are. With one wrong line, nothing is
added. The columns are those of [Add several](add-several.md), up to 5,000
hosts. Each new host is checked by ping. To have Sentinel look at each device
and suggest checks, use **Add several** in the browser instead.

For a complete copy of Sentinel, with everything in it, use a
[backup](backups.md).

## All commands

| Command | What it does |
| --- | --- |
| `export`, `import` | Hosts out to a CSV file, and in from one |
| `reset-user` | Lets somebody back in |
| `setup-code` | A new code for [first-run setup](first-run-setup.md) |
| `load-breached-passwords` | An offline list for the [password rules](local-accounts.md) |
| `backup`, `backups`, `backup-key` | Make and list [backups](backups.md), and show their key |
| `restore` | [Restore a backup](restore.md), or undo that |
| `migrate` | Brings the database up to this version without starting the server, after a backup. The server does the same when it starts |
| `verify-audit-log` | Checks the [audit log](audit-log.md) |
| `compare-v1` | Compares with Sentinel 1 while both run |
| `healthcheck` | Exits with an error unless the server answers |
| `version`, `help` | |

Each uses the same settings as the server
([Configuration](configuration.md)). `sentinel-server`, the older name, still
works.
