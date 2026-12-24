# Alert channels

An **alert channel** is a way for alerts to leave Sentinel. Email is there
from the start and uses the mail server in **Admin > Settings**. Add others
next to it; all of them are optional, and you can have several of a kind.

| Channel | Messages arrive | You need |
| --- | --- | --- |
| **Microsoft Teams** | in one Teams channel or chat | the address of a workflow |
| **Webex** | with a person, or in a space | the token of a bot |
| **ntfy** | on phones and desktops with the free ntfy app | nothing, or your own ntfy server |
| **Text by email** | as a text message | a service that turns email into texts |
| **Webhook** | in any system that takes JSON | its address |

**Configure > Integrations** lists them with how they do and what uses them.
Choose one to set it up, or **+ Channel** to add one.

## Two ways to use a channel

- **For people:** email, Webex, ntfy and text. Each person adds the channel
  to how they are reached, with their own address, severity and hours. See
  [Alerts](alerts.md).
- **For a place:** Teams, webhooks, and a Webex space or ntfy topic that you
  enter as the channel's **address**. An alert action names the channel
  itself, and everyone who reads that place sees the message.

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
add the bot to it and enter the space's id.

**ntfy.** Without your own server, messages go through ntfy.sh, and **anyone
who knows a topic's name can read it**. Choose a name nobody can guess, or
run your own server and give Sentinel a token.

**Text by email.** For services that give each number an email address. Do
not count on the free addresses of phone carriers: AT&T closed its in 2025,
and others are closing theirs.

**Webhook.** Sentinel sends JSON by POST or PUT, with headers you choose.
You can write the JSON yourself. These are filled in:

| Text | Becomes |
| --- | --- |
| `{ALERT.SUBJECT}`, `{ALERT.MESSAGE}` | the message |
| `{EVENT.KIND}` | `problem`, `recovery`, `update` or `test` |
| `{EVENT.SEVERITY}` | `information` to `disaster` |
| `{EVENT.NAME}`, `{EVENT.ID}`, `{EVENT.URL}` | the problem |
| `{HOST.NAME}` | the host |
| `{ACTION.NAME}` | the alert action |

Every macro listed in [Alerts](alerts.md) works here too.

## Test it

Send a test after each change, also while the channel is still turned off.
The [delivery log](alerts.md#delivery-log) shows what the other side
answered.

## Change what the messages say

Under a channel's settings are its texts: **Problem**, **Recovery** and
**Update** (still open, worse, acknowledged, commented). Choose whether you
write one for this channel only or for every channel; a channel's own text
wins. **+ Macro** puts in a detail such as the host's name, and the preview
shows an example. See [Alerts](alerts.md#change-the-texts) for all macros.

## Secrets

Tokens, header values and the addresses of Teams and webhooks are encrypted
and never shown again. Leave them empty when you change something else, and
they stay. If you move a channel to another server, you have to enter its
token again.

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
