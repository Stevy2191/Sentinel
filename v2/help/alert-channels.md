# Alert channels

An **alert channel** is a way for alerts to leave Sentinel. Email is there
from the start and uses the mail server in **Admin > Settings**. Add others
next to it; all of them are optional, and you can have several of a kind.

| Channel | Messages arrive | You need |
| --- | --- | --- |
| **Microsoft Teams** | in one Teams channel or chat | the address of a workflow |
| **Webex** | with a person, or in a space | the token of a bot |
| **Slack** | in one Slack channel | the address of an incoming webhook |
| **Discord** | in one Discord channel | the address of a webhook |
| **ntfy** | on phones and desktops with the free ntfy app | nothing, or your own ntfy server |
| **Pushover** | on phones and desktops with the Pushover app | an application token |
| **Gotify** | on Android phones and in browsers | your own Gotify server |
| **Text message** | on any phone | an account with Twilio, Telnyx or Plivo |
| **Text by email** | as a text message | a service that turns email into texts |
| **SIGNL4** | on phones, by push, text or call, by duty schedule | a SIGNL4 team |
| **PagerDuty** | the same | a PagerDuty service |
| **Apprise** | in over 100 other services | your own Apprise API server |
| **Webhook** | in any system that takes JSON | its address |

If you only want alerts on your phone for free, start with ntfy.

**Configure > Integrations** lists them with how they do and what uses them.
Choose one to set it up, or **+ Channel** to add one.

## Two ways to use a channel

- **For people:** email, Webex, ntfy, Pushover and text messages. Each person adds the channel
  to how they are reached, with their own address, severity and hours, on
  their profile. An administrator can do it for them under **Alerting >
  Users and media**. See [Alerts](alerts.md).
- **For a place:** Teams, Slack, Discord, Gotify, SIGNL4, PagerDuty, Apprise
  and webhooks, and a Webex space, ntfy topic, Pushover group or phone
  number that you enter in the channel's settings as **Shared ...
  (optional)**. An alert action names the channel itself, and everyone who
  reads that place sees the message.

Leave the shared field empty if you only want to reach people one by one.
With ntfy, for example, each person has a topic of their own, and a shared
topic is one more that the whole team follows. Do not use the same topic for
both, or the same alert can arrive twice.

A message to a place is about every host that the action is about, also
hosts that some of its readers may not see in Sentinel. Give the action a
condition, such as a site, if that matters.

## Set up each kind

**Microsoft Teams.** In Teams, open the channel's menu, choose
**Workflows**, and add the workflow that posts to a channel when a webhook
request is received. Copy the address it shows. Anyone who has this address
can post there, so Sentinel treats it as a secret.

**Webex.** Make a bot at developer.webex.com and copy its token. The bot can
write to people in your organization by their email address. To use a space,
add the bot to it and enter the space's id as **Shared space id**.

**ntfy.** Without your own server, messages go through ntfy.sh, and **anyone
who knows a topic's name can read it**. Choose a name nobody can guess, or
run your own server and give Sentinel a token.

**Slack.** Make an app at api.slack.com/apps, turn on **Incoming
Webhooks**, add one for the channel and copy its address.

**Discord.** Open the channel's settings, then **Integrations** and
**Webhooks**, make one and copy its address. For a thread, add
`?thread_id=` and the thread's id.

**Pushover.** Make an application at pushover.net and enter its token. Each
person enters their own **user key**; a **Shared group key** reaches a whole
Pushover group. With **emergency** on, a Disaster
sounds every minute for up to 50 minutes, until someone confirms it in the
Pushover app or the problem is acknowledged or over in Sentinel.

**Gotify.** In Gotify, make an application and copy its token. Everyone who
signs in to that Gotify account gets the messages. There is no official app
for iPhones.

**Text message.** You need an account and a number with one of these
providers; both cost money. In the US, every number that sends texts must be
registered first, which the provider does with you and which can take days
to weeks. Then enter:

| Provider | What to enter |
| --- | --- |
| Twilio | the Account SID, an API key with its secret, and the number or messaging service (`MG...`) |
| Telnyx | an API key and the number |
| Plivo | the Auth ID, the Auth token and the number |

A message is one text of at most 160 characters. "Sent" in the delivery log
means that the provider took it; if it does not arrive, look for the message
id in the provider's own log.

**SIGNL4 and PagerDuty.** For SIGNL4, enter the **team secret**, the last
part of the team's webhook address. For PagerDuty, add an **Events API v2**
integration to a service and enter its key; accounts in the EU also need the
address `https://events.eu.pagerduty.com`. A problem is one alert there.
Acknowledging it in Sentinel, or its end, does the same over there, but not
the other way around. Turn **repeat** off in the action's step, since these
services remind people themselves. A test opens a real alert; close it
there.

**Apprise.** Run the Apprise API server, save your services there under a
key, and enter the server's address, the key and, if you like, a tag. This
is the way to reach Telegram, Matrix, Signal and many others.

Do not run your own ntfy, Gotify or Apprise on the same machine as Sentinel:
if that machine goes down, its alert goes down with it.

**Text by email.** For services that give each number an email address. Do
not count on the free addresses of phone carriers: AT&T closed its in 2025,
and others are closing theirs.

**Webhook.** Sentinel sends JSON by POST or PUT, with headers you choose.
You can write the JSON yourself. These are filled in:

| Text | Becomes |
| --- | --- |
| `{ALERT.SUBJECT}`, `{ALERT.MESSAGE}` | the message |
| `{EVENT.KIND}` | `problem`, `acknowledged`, `update`, `recovery` or `test` |
| `{EVENT.SEVERITY}` | `information` to `disaster` |
| `{EVENT.NAME}`, `{EVENT.ID}`, `{EVENT.URL}` | the problem |
| `{HOST.NAME}` | the host |
| `{ACTION.NAME}` | the alert action |

Every macro listed in [Alerts](alerts.md) works here too.

## Test it

Send a test after each change, also while the channel is still turned off.
You can send one every half minute, and 30 a day.
The [delivery log](alerts.md#delivery-log) shows what the other side
answered.

## Change what the messages say

Under a channel's settings are its texts: **Problem**, **Recovery** and
**Update** (still open, worse, acknowledged, commented). Choose whether you
write one for this channel only or for every channel; a channel's own text
wins. **+ Macro** puts in a detail such as the host's name, and the preview
shows an example. See [Alerts](alerts.md#change-the-texts) for all macros.

## Secrets

Tokens, keys, passwords, header values and the addresses of Teams, Slack,
Discord and webhooks are encrypted and never shown again. They only go out
over `https://`, also inside your own network, so a Gotify, Apprise or ntfy
server of your own needs a certificate, for example from your reverse
proxy. Leave them empty when you change something else, and
they stay. If you move a channel to another server, you have to enter its secrets
again.

## When a channel does not work

Sentinel tries again after 30 seconds, 2 minutes and 10 minutes, or later if
the other side asks for that. If a message still fails, the problem's
timeline and the delivery log say why. A wrong token or address is not tried
again.

## Who can change channels

People with the **Manage settings** permission who are not limited to some
sites. Sentinel asks for a fresh two-step code first. A channel that an
alert action uses cannot be deleted. Deleting one also removes it from
everyone who had added it.
