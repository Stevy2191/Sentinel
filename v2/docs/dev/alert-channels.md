# Alert channels (developer notes)

`sentinel-notify` is how a message leaves Sentinel. It only sends: no
database, no people, no retries. The caller gives a channel's settings, an
address and a `Message`, and gets a `Receipt` or a `SendError`.

```rust
let out = Outbound::new(ExactNames)?;           // once; share it
let channel = Channel::Teams(serde_json::from_value(settings)?);
channel.check()?;                               // when settings are saved
channel.check_address("alex@example.org")?;     // when an address is saved
match channel.send(&out, address, &message).await {
    Ok(receipt) => { /* log receipt.status, receipt.answer */ }
    Err(e) => { /* e.message, e.retry, e.maybe_done */ }
}
```

| Channel | Settings | Address |
| --- | --- | --- |
| `teams` | `url` (secret): a Workflows webhook | none, the workflow decides where it goes |
| `webex` | `token` (secret), `api_url` (default `https://webexapis.com/v1`; Webex for Government has its own) | a person's email or a space id |
| `slack` | `url` (secret): an incoming webhook | none |
| `discord` | `url` (secret): a channel's webhook, `?thread_id=` works | none |
| `ntfy` | `url` (default `https://ntfy.sh`), `token` (secret, optional) | a topic |
| `pushover` | `token` (secret), `emergency` | a user or group key |
| `gotify` | `url`, `token` (secret) of an application | none |
| `twilio` | `account`, `api_key` (optional), `secret` (secret), `from`: a number or `MG...` | a phone number |
| `telnyx` | `token` (secret), `from` | a phone number |
| `plivo` | `account`, `secret` (secret), `from` | a phone number |
| `signl4` | `secret` (secret): the team secret | none |
| `pagerduty` | `key` (secret), `api_url` for the EU | none |
| `apprise` | `url` of an Apprise API server, `key` (secret), `tag`, `user`, `password` (secret) | none |
| `webhook` | `url` (secret), `method`, `headers` (values secret), `template` | none; available as `{ALERT.SENDTO}` |
| `sms` | `gateway` (optional) | a phone number, or a full address at a gateway |

Those of an outside service also have `api_url`, its address, mainly for
tests. Every settings struct reads from JSON and refuses unknown fields. Errors
from `check` name the field.

`sms` sends nothing itself: `sms::email` makes the email (at most 160
characters, no subject) and the caller sends it with the mail settings.
Carriers in the US have been closing their free gateways (AT&T's closed in
June 2025), so do not present this as something that works for any phone.

The providers for texts are in `texting.rs`. `texting::number` turns what
people type into `+15551234567`; ten digits are a US or Canadian number. A
text is one segment of 160 characters.

**Incidents elsewhere.** SIGNL4 and PagerDuty keep an incident per problem.
`Message.key` is the same for every message about one problem
(`sentinel-problem-7`, from the server's name and the problem's id), and
`Kind::Acknowledged` and `Kind::Recovery` acknowledge and close it there.
Never put messages for these two together in a digest. Pushover's emergency
messages carry the key as their tag, so that the end of the problem can stop
the sound.

**Apprise** is only spoken to over HTTP: no Python in Sentinel, and which
services it reaches is set on that server. It answers 424 when some of its
services failed; that is not tried again, since the others would get it
twice.

## Rules

- **Text is plain text.** Subject, text and macro values partly come from
  devices. The channel escapes them for its own format: Teams shows text runs
  (a `TextBlock` would read Markdown), Webex gets escaped Markdown so that a
  device named `<@all>` can't notify a whole space, and a webhook's template
  is parsed as JSON *before* its macros are filled, so a value can't add
  fields. Control characters and Unicode direction overrides are removed.
  Don't escape before calling this crate.
- **Links go in `Message.links`,** the most useful first. They become buttons,
  or named links. ntfy opens the first one on a tap; a text message holds
  only the first.
- **Redirects are never followed,** not even to the same host: a followed 301
  or 302 turns the POST into a GET, whose 200 would look like a sent alert.
- **10 seconds, 64 KiB.** The time covers the whole request. 2,000 bytes of
  the answer are kept for the delivery log.
- **Secrets only go over https,** or to this same machine.
- **Secrets stay out of the log.** Tokens, header values, ntfy topics and the
  path and query of the address are replaced by `***` in answers and errors.

## Trying again

`SendError.retry` says whether it can help:

| Value | When |
| --- | --- |
| `No` | Wrong settings or address, a redirect, any other 4xx |
| `Yes` | No connection, no answer in time, 408, 425, 5xx, 429 |
| `After(time)` | The same statuses with a `Retry-After`, at most an hour |

`maybe_done` is true when the request went out but no answer came. Trying
again can then send a message twice. For an alert that is better than not at
all; a ticket needs a look first.

A Teams workflow answers 202 before it posts. If it fails after that, only
its run history in Power Automate shows it.

## In the server

`crates/sentinel-server/src/alerts/channels.rs`, migration 0047, API
`/alert-channels`. The `KINDS` table says for each kind which settings are
secret, which one names the server they go to, whether people can have it as
media, and whether its settings alone say where messages go.

- `alert_channels.settings` holds what is not secret; `secrets` is one JSON
  object, sealed for `alert_channel:<id>`. `channels::ready` puts them
  together and gives a `Ready`: email, SMS or an HTTP `Channel`.
- **The API never returns a secret,** only which are set (`secrets_set`), the
  names of a webhook's headers and the `server` that messages go to. A secret
  that is left out of a change stays, `""` removes it.
- **A kept secret cannot move to another server** (`merge`): otherwise
  someone could read a token by pointing the channel at a server of theirs.
- Changes need `settings.manage` everywhere and a recent MFA code, and are in
  the audit log without secrets.
- `deliver::send_due` reads the channels once per batch and picks the
  sender. `Retry::After` can only make the wait longer.
- `media::test_refused`: a test each half minute, and 30 a day per person,
  since anyone can enter a number and texts cost money. Changing somebody
  else's media takes what changing their account takes (`may_change_media`).
- `address` is where messages to the channel itself go. Actions can only name
  a channel that has one or needs none.

## Adding a channel

1. A module with a `Settings` struct (`deny_unknown_fields`, secrets as
   `SecretString`), `check`, `check_address` and `send`.
2. Build the request with `outbound::Call` and list every secret in
   `Call.secrets`. Never use reqwest directly.
3. A variant in `Channel` and its name in `Channel::read`, and a test in `tests/channels.rs` against the
   local server, including text that tries to be markup.
4. In the server: a line in `KINDS`, what it cannot do without in
   `required`, and its settings in the texts of `ChannelInput`. No migration.
5. Its fields in `CHANNEL_KINDS` (`web/src/alerts/channels.ts`).
6. A section in `help/alert-channels.md`.
