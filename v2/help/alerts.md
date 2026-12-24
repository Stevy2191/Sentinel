# Alerts

Sentinel tells people about problems by email, and by Teams, Webex, ntfy,
text message or webhook if you add an [alert channel](alert-channels.md).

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
| **Now Disaster** | It got worse |
| **Resolved** | It is over. Only those who were told get this one |

You hear only of hosts you may see. Someone limited to the Annex gets
nothing about HQ.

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
**Warning** and up, always. You can change that, turn it off, and add more
addresses, also on other [channels](alert-channels.md). For each one you
choose

- the **lowest severity** you want to hear of,
- **when**: a [time period](time-periods.md), such as After hours.

Outside its hours an address gets nothing, not even that a problem is over.
If a problem repeats, you hear of it when your hours begin.

## Actions: who is told what, and when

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

Acknowledging a problem stops the steps, unless a step says to go on.

A new or changed action looks at problems from then on, so a change never
sets off messages about old ones. Turning an action off ends what it has
under way.

## Delivery log

Every message is in the delivery log: to whom, by what, about which problem,
and what the other side answered. A message that fails is tried again after
30 seconds, 2 minutes and 10 minutes, unless that cannot help. If it still fails, the problem's
timeline says so. The log keeps 90 days
([Data retention](data-retention.md)).

## Who can change what

Everyone sets how they are reached. Changing it for others needs the
**Manage users** permission; actions and the delivery log need **Manage
settings**.

Until the pages for this are there, use the API: `/api/v2/media`,
`/api/v2/alert-actions` and `/api/v2/delivery-log`, see [the API](api.md).
