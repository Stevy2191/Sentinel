# AI assistants

Connect Claude, or another AI app that speaks MCP, and ask it things like:

- *What is wrong at the Annex right now, and since when?*
- *Which of my switches have no temperature check?*
- *Add these five printers and watch their toner.*
- *Why did nobody get a message last night?*

It looks and tests by itself. When something has to change, it writes a
plan, and **nothing happens until you say yes in Sentinel**.

Open **Configure > Integrations > AI assistants**.

## Turning it on

AI assistants are off until an administrator chooses **Turn on**. **Turn
off** stops all of them at once.

What an assistant reads goes to the company behind it: names, addresses,
problems and settings of your network. Turn this on only if that is fine
for you.

## Connecting Claude Code

1. Choose **+ Connect**. Give it a name, such as `Claude`, so you can tell
   later what each one did.
2. Choose what it may do: **Look, test and propose**, or **Only look**.
3. Sentinel shows a command, once. Run it on your computer:

   ```bash
   claude mcp add --transport http sentinel https://monitor.example.org/mcp \
     --header "Authorization: Bearer sntl_..."
   ```

4. Start `claude` and ask: *What does Sentinel say?*

Your computer has to reach Sentinel's address. Sentinel does not have to be
on the internet for this.

**Another app?** Any app that takes the address of an MCP server (the
*streamable HTTP* kind) and a header works: use the address and the
`Authorization` header from the command.

**No Connect button?** It needs the **Use the API** permission
([Users, roles and sites](users-and-roles.md)).

The connection works for 90 days. To end it sooner, revoke its token on
[your profile](your-profile.md), under **API tokens**.

## What it may do

It works **as you**: it sees the sites that you see, and no change does
more than you may do.

| | Such as | |
| --- | --- | --- |
| **Look** | Hosts, problems, graphs, maps, settings, the Help | By itself |
| **Test** | Ping, traceroute, ports, a certificate, one SNMP value | By itself |
| **Small actions** | Acknowledge, comment, check now | Asks you first |
| **Changes** | Add hosts and checks, thresholds, tags, downtimes, alert rules | Asks you first |
| **Only you** | Deleting, accounts, passwords and keys, sign-in, backups, server settings | It explains how |

An administrator can let small actions go by themselves, in the same
table.

It never sees passwords, communities or keys, who watches what on your
media servers, or other people's accounts. **Do not type a password into the
conversation.** Where one is needed, it tells you where in Sentinel to type
it.

## Saying yes or no

What an assistant wants to change is under **Waiting for your yes**:

- its title and reason, in the assistant's words, and
- each step in **Sentinel's** words: what it does, to what, and what each
  field is now and will be. Decide by these.

**Yes, do it** runs the steps in order, as you. It stops at the first one
that fails and says why; the steps before it stay done. **No** takes a word
for the assistant, so that it can do better.

Only you can answer, and only here: a *yes* typed into the conversation does
nothing. After 7 days without an answer a plan is dropped. If what it
changes was changed by somebody meanwhile, Sentinel refuses: say no, and
let the assistant look again.

If [every change waits for review](pending-changes.md), a yes puts the
changes there.

To undo a change, see [Earlier versions](earlier-versions.md).

## What it did

**Recent activity** lists what your assistants looked at, tested and
proposed in the last 30 days. All of it is in the [audit log](audit-log.md)
too, and every change is there as yours.

## When something does not work

- **404, "turned off":** an administrator has to turn AI assistants on.
- **401:** the token is wrong, expired or revoked. Connect again.
- **403:** the token is not one for assistants. Use **+ Connect**: tokens
  for scripts that change things are refused here, because they could change
  things without your yes.
- **"This token only reads":** connect again with **Look, test and
  propose**.
- **"Too many questions in a minute":** 120 a minute is the most. It goes on
  by itself a little later.
