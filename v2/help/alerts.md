# Alerts

Sentinel tells people about problems by email, and by chat, push or text
message if you add an [alert channel](alert-channels.md) such as Teams, Slack
or ntfy.

## Turn them on

1. Set the mail server and the sender in **Admin > Settings**, and send
   yourself the test mail there.
2. Set the **external URL** in the same place, so messages link to the
   problem.

That is all. The action **Tell the team** is there from the start: everyone
with an email address hears of every **High** and **Disaster** problem, again
every 30 minutes until someone acknowledges it, and once more when it is
over. Problems that were open before you updated to this version are not
announced.

## What people get

| Message | When |
| --- | --- |
| **High: core-sw-01 is down** | A problem people should hear of |
| **Still open after 30 minutes** | Nobody has acknowledged it yet |
| **Alex is on it** | Someone acknowledged it. The others can lean back; repeats stop |
| **Now Disaster** | It got worse than what you were last told. When it only goes back and forth, you hear of it once |
| **Resolved** | It is over. Only those who were told get this one |

You hear only of hosts you may see. Someone limited to the Annex gets
nothing about HQ.

Emails say what broke, where, since when and what the check said, with a
button that opens the problem.

**Jokes in alerts** in **Admin > Settings** puts a funny line below all that. It is off
until you turn it on, and a Disaster never has one.

## Acknowledge from the message

Messages that go to you also have an **Acknowledge** button. It opens a page
that shows the problem and asks once more; you don't have to sign in. If
several problems came in one message, it is for all of them.

- The link works **once**, for **24 hours**. An administrator can change the
  hours in **Admin > Settings**; 0 leaves the button out.
- It can do nothing but acknowledge these problems, in your name. Whoever
  you forward the message to can use it, so forward with care.
- It needs the **external URL**, and you need the permission **Work on
  problems**.
- Email and Webex have it, and ntfy if the channel has a token. Teams,
  webhooks and text messages don't, because the message isn't for one
  person or has no room.

## Change the texts

Each message has a subject and a text you can change in **Configure >
Integrations**, under a channel: for every channel or for that one. Macros such as `{HOST.NAME}` stand for the details:

| Macro | Stands for |
| --- | --- |
| `{EVENT.NAME}` | The problem, such as "core-sw-01 is down" |
| `{EVENT.OVER}` | That it is over, such as "core-sw-01 is back up" |
| `{EVENT.SEVERITY}`, `{EVENT.STARTED}`, `{EVENT.DURATION}` | Its severity, when it began, how long it has lasted |
| `{HOST.NAME}`, `{HOST.IP}`, `{HOST.PLACE}`, `{SERVICE.NAME}` | Where it is |
| `{ITEM.VALUE}` | What the check says |
| `{EVENT.AFFECTED}` | How many other hosts it cuts off, and the first ten by name |
| `{USER.NAME}`, `{UPDATE.NOTE}` | Who acknowledged or commented, and what they wrote |
| `{EVENT.CLOSE.NOTE}` | Why it closed, if there is a note |
| `{EVENT.URL}`, `{EVENT.ID}` | Its page and its number |
| `{ACTION.NAME}`, `{SERVER.NAME}` | The alert action and this Sentinel |

A line whose macros are all empty is left out, so `Service: {SERVICE.NAME}`
is not there when the host itself is down. The link to the problem is added
by itself. A preview shows the result with an example before you save.

## Many at once

What comes up within a few seconds reaches you as **one message** that lists
it all, worst first: what is new, still open, changed and over.

If something big breaks, an address gets at most 20 messages in 10 minutes.
After that one comes every 5 minutes, with everything since the last. A new
**Disaster** does not wait. You can change both numbers in
**Admin > Settings**. Webhooks always get each alert by itself.

## When nobody is told

- The host or service is in [downtime](downtime.md), or alerts are off for
  the host.
- Another problem causes it, see
  [One outage, one alert](one-outage-one-alert.md).
- It is suppressed, or it keeps going up and down.
- Someone acknowledged it.

When that ends and the problem is still open, people are told at once. The
problem's timeline shows who was told and when, and if nobody was, why.

## How you are reached

Everyone starts with email to the address of their account, for problems of
**Warning** and up, always. Under **How you get alerted** on
[your profile](your-profile.md) you can change that, turn it off, add more
addresses, also on other [channels](alert-channels.md), and send yourself a
test. For each one you choose

- the **lowest severity** you want to hear of,
- **when**: a [time period](time-periods.md), such as After hours.

Outside its hours an address gets nothing, not even that a problem is over.
If a problem repeats, you hear of it when your hours begin.

## Actions: who is told what, and when

Open **Alerting > Actions**. The list says in short what each one does; choose
one to change it, or **+ Action** for a new one.

An action says **which problems** it is about, and what happens in **steps**.

**Conditions** can ask for the severity, the folder or site, a host group, a
host, a tag, the service's name (`HTTP*` works), text in the problem, or a
time period; each can be turned around with "not". All must be true, or any
of them, or you write a formula with their letters: `A and (B or C)`.

**Steps** send a message to everyone, a [user group](user-groups.md), one
person, or a channel such as Teams, some time after the problem began, once or repeated. For example:

| Step | When | Who |
| --- | --- | --- |
| 1 | at once, every 30 minutes | Network team |
| 2 | after 60 minutes | the IT Director |

A step can also open a ticket in [Zoho Desk](zoho-desk.md).

Acknowledging a problem stops the steps, unless a step says to go on.

A new or changed action looks at problems from then on, so a change never
sets off messages about old ones. Turning an action off ends what it has
under way. **Tell the team** can be changed and turned off, not deleted.

**Replay against a past problem** tries an action, also before you save it: it
shows who would have been told, when, and what would have held it back.
Nothing is sent. It uses the people, settings and severity of today.

## Delivery log

Every message is in **Alerting > Delivery log**: to whom, by what, about
which problem, and what the other side answered. A message that fails is
tried again after 30 seconds, 2 minutes and 10 minutes, unless that cannot
help. If it still fails, the problem's
timeline says so. The log keeps 90 days
([Data retention](data-retention.md)).

## Who can change what

Everyone sets how they are reached. Changing it for others, in **Alerting >
Users and media**, needs the **Manage users** permission; actions and the delivery log need **Manage
settings**.
