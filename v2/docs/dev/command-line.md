# The `sentinel` command (developer notes, phase 4 H6)

User-facing: `help/command-line.md`.

| Part | What |
| --- | --- |
| `crates/sentinel-server/src/cli.rs` | Part of the program, not the library: arguments, questions, what is printed. `HELP` lists every command |
| `src/command.rs` | What `export`, `import` and `reset-user` do. Tests: `tests/command.rs` |
| `backups/`, `compare_v1.rs`, ... | What the others do |

It is the server's own program: without a command it starts the server. The image
has it as `/usr/bin/sentinel-server` (entry point, health check) and as the link
`/usr/bin/sentinel`, which is what people type.

- **No sign-in.** Whoever can start it can read the database and the secret key. It
  acts as `Access::system()`, through the same functions as the API, so the same rules
  and audit entries apply. The actor is `command::actor()`.
- **A running server notices.** The scheduler reads hosts again every 5 seconds, and a
  reset bumps `token_version`, which every request checks.
- **`import` is one transaction**, and looking first is the same run rolled back. A
  wrong line takes back only its savepoint, so all wrong ones are told at once.
  `export` writes what `several.rs` reads. Labels that Sentinel sets are left out: they
  come back by themselves.
- **`reset-user` makes the password** (100 random bits) instead of asking for one, so
  none ends up in a shell's history. It has to be changed at the next sign-in.
- The image has no shell and its disk is read-only: files go through standard input and
  output.

A new command: `run` and `HELP` in `cli.rs`, and the table in the Help article.
