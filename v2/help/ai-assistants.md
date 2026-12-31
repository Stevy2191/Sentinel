# AI assistants

Connect Claude, or another AI app that speaks MCP, and ask it things like:

- *What is wrong at the Annex right now, and since when?*
- *Which of my switches have no temperature check?*
- *Add these five printers and watch their toner.*
- *Why did nobody get a message last night?*
- *Stop monitoring the service `backup` on this server.*

Each assistant has **its own access and its own name**. It never signs in as you.
You choose for each one whether it only looks, and you can shut it out with
one click. When something has to change, it writes a plan, and **nothing
happens until you say yes in Sentinel**.

This page is for administrators.

Open **Configure > Integrations > AI assistants**.

## Turning it on

AI assistants are off until you choose **Turn on**. **Turn off** stops all of
them at once.

What an assistant reads goes to the company behind it: names, addresses,
problems and settings of your network. Turn this on only if that is fine
for you, or use a [local model](#connecting-a-local-model).

## Connecting Claude (app, website, phone)

Works with every plan that has custom connectors, such as Pro. On Team and
Enterprise plans, an owner adds the connector.

1. Choose **+ Connect**. The app is **Claude (app, website, phone)** already.
   Copy the address.
2. In Claude: **Customize > Connectors > Add custom connector**. Paste the
   address and choose **Add**. Then choose **Connect**.
3. Sentinel opens and asks **Let Claude in?** Sign in to Sentinel if you are
   not. Choose what it may do, and **Let it in**.
4. Turn Sentinel on in a chat: **+ > Connectors**. Ask: *What does Sentinel
   say?*

You sign in to say yes. Claude does not get your account, and never sees your
password.

**It has to reach Sentinel.** Claude's servers connect, not your phone, so the
address needs `https://` and has to be open to the internet. The rest of
Sentinel can stay inside: see below. ChatGPT connects the same way.

### Opening only what is needed

With a reverse proxy or a tunnel (such as Cloudflare Tunnel), give the
assistants a name of their own, such as `mcp.example.org`, and publish only
these paths of Sentinel there:

- `/mcp`
- `/oauth/register` and `/oauth/token`
- `/.well-known/oauth-protected-resource` and what is below it
- `/.well-known/oauth-authorization-server`

Then choose **+ Connect > Another address on the internet**, and save
`https://mcp.example.org`. The page where you say yes stays at Sentinel's usual
address. Claude's requests come from `160.79.104.0/21`
([Anthropic's list](https://platform.claude.com/docs/en/api/ip-addresses)), so
the firewall can refuse all others. Do not put another sign-in page, such as
Cloudflare Access, before these paths: Claude cannot get past it.

## Connecting Claude Code

1. Choose **+ Connect** and the app **Claude Code**. Give it a name, such as `Claude`, so you can tell
   later what each one did.
2. Choose what it may do: **Only look**, or **Look, test and propose**.
3. Sentinel shows a command, once. Run it on your computer:

   ```bash
   claude mcp add --transport http sentinel https://monitor.example.org/mcp \
     --header "Authorization: Bearer sntlai_..."
   ```

4. Start `claude` and ask: *What does Sentinel say?*

Your computer has to reach Sentinel's address. Sentinel does not have to be
on the internet for this.

Give each app its own connection, so that you can shut out one and keep the
others.

## Connecting a local model

A model that runs on your own computer or server works too. Then nothing that
it reads leaves your network. The model runs in an app, and the app connects to
Sentinel. Choose **+ Connect**, and then the app under **App**:

- **LM Studio:** **Program > Install > Edit mcp.json**, and paste what Sentinel
  shows. If other servers are in the file, add only the `sentinel` part.
- **Open WebUI**, which also runs models from Ollama: as its administrator,
  **Settings > Integrations > Connectors > + > MCP**. Name it `Sentinel`, give
  the address and the key that Sentinel shows (**Auth: Bearer**), and save. Then
  turn it on in a chat: **+ > Tools > Sentinel**.
- **Another app:** any app that takes the address of an MCP server (the
  *streamable HTTP* kind) and a header.

Choose a model that can **use tools**, and give it room: Sentinel's tools and
answers are long, so set a context of 32,000 tokens or more. Small models make
more mistakes. Start with **Only look**.

## Shutting one out

Under **Connected**, choose **Shut out**. Its very next question is refused,
and what it proposed is refused too. Nothing else changes: your own sign-in,
your API tokens and the other assistants go on.

- **Let in** lets it back in. An app that signs in, such as Claude's, may ask
  you to connect it again.
- **New key** is for a key that somebody else may have seen. The old one stops
  working at once.
- **Remove** is for good.

An assistant that nobody used for 90 days is shut out by itself.

## What it may do

Choose it for each assistant, at any time. It counts from the next question
on.

| | Such as | Only look | Look, test and propose |
| --- | --- | --- | --- |
| **Look** | Hosts, problems, graphs, maps, settings, the Help | Yes | Yes |
| **Test** | Ping, traceroute, ports, a certificate, one SNMP value | No | Yes |
| **Change** | Hosts, checks, thresholds, tags, downtimes, alert rules, comments, acknowledging | No | After your yes |
| **Delete, accounts, passwords and keys, sign-in, backups, server settings** | | No, it explains how | No, it explains how |

A **Test** of a name that Sentinel does not know, or of an IPv6 address on the internet,
also waits for your yes: both can carry information to whoever owns them.

It sees every site. It never sees passwords, communities or keys, who watches
what on your media servers, or people's accounts. **Do not type a password
into the conversation.** Where one is needed, it tells you where in Sentinel to
type it.

## Saying yes or no

What an assistant wants to change is under **Waiting for your yes**. While
something waits, **Integrations** in the menu shows how many:

- its number, such as *Plan 12*, which the assistant knows it by too,
- its title and reason, in the assistant's words, and
- each step in **Sentinel's** words: what it does, to what, and what each
  field is now and will be. Decide by these. **Takes away** lists the
  hosts that will no longer be behind another one.

**Yes, do it** runs the steps in order. The audit log has them as yours, since you
said yes, and says which assistant asked. It stops at the first one
that fails and says why; the steps before it stay done. **No** takes a word
for the assistant, so that it can do better.

Only an administrator can answer, and only here: a *yes* typed into the conversation does
nothing. After 7 days without an answer a plan is dropped, and an assistant can
take back its own plan while it waits. If what it
changes was changed by somebody meanwhile, Sentinel refuses: say no, and
let the assistant look again.

If [every change waits for review](pending-changes.md), a yes puts the
changes there.

To undo a change, see [Earlier versions](earlier-versions.md).

## What it did

**Recent activity** lists what the assistants looked at, tested and proposed in
the last 30 days. All of it is in the [audit log](audit-log.md) too, under the
assistant's own name.

## When something does not work

- **404, "turned off":** an administrator has to turn AI assistants on.
- **Claude says that it could not reach the server:** open
  `https://<address>/.well-known/oauth-protected-resource/mcp` from outside your
  network, such as on a phone without Wi-Fi. It has to show a short text with
  the address in it. If it shows another address, set the right one under
  **Another address on the internet**.
- **"Sentinel does not know this app":** only Claude, ChatGPT and programs on
  your own computer sign in. Connect others with a key.
- **401:** the key is wrong, or the assistant is shut out. Look under
  **Connected**.
- **"You only look here":** choose **Look, test and propose** for it.
- **"Too many questions in a minute":** 120 a minute is the most. It goes on
  by itself a little later.
