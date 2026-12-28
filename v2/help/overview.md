# Overview

The page Sentinel opens with. It answers one question: is everything all
right?

- **The top line** says it in one sentence, with how many hosts and services
  you have and in which state. Click a number to see those. **Site** narrows
  the whole page to one site. A website or domain name without a host check
  counts as up when its services are OK. [Outside services](outside-services.md)
  have a number of their own.
- **Planned work is not an alarm.** What is in [downtime](downtime.md) counts
  as "in downtime", whether it is up or down, and the top line stays green.
  "Affected" is what cannot be reached, or fails, only because of that work.
- **Active problems** are the [problems](problems.md) nobody has
  acknowledged, the worst first. Click one for everything about it, or press
  **Ack** to say that you are on it.
- **Open problems** shows how many there were at a time, without those in
  downtime. The colors tell how
  bad they were. A dot means that alerts were sent. Rest the
  pointer on a bar for the numbers.
- **Noisiest** are the checks that raised the most problems in 7 days: fix
  them, or give them other [thresholds](thresholds-and-settings.md).
- **Availability** is how much of the time hosts were up, for each category
  (see [Tags and labels](tags-and-labels.md)) or site.
  [Scheduled downtime](downtime.md) does not count, and neither does the time
  before a host was added. A website or domain name without a host check was
  down while its web page, port, DNS or push check was critical; a certificate
  or domain name that runs out soon does not count as down. **Not counted** are
  hosts that are paused, disabled or without any checks, and Sentinel's own.
- **Planned downtime** is the [downtime](downtime.md) that goes on now and
  what comes next. A recurring one shows its next time.
- **Recently fixed** are the last 50 problems that ended, with what fixed
  them if someone wrote it down (**This fixed it** on a comment), or else
  how they ended. Those marked **Needs a fix note** still have a
  [ticket](zoho-desk.md) that waits for it. Problems that began in a planned
  downtime are left out.

How the Sentinel server itself is doing is on
[System health](system-health.md). When it struggles, that is a problem
like any other.

It updates by itself (see
[Lists and live updates](lists-and-live-updates.md#live-updates)). To open
another page first when you sign in, change **Start page** in
[your profile](your-profile.md).

## Getting started

On a new install, a card at the top lists the first steps, each with a link
to the page and to how it is done:

1. [Add something to monitor](add-a-device.md).
2. [Make folders](folders-and-sites.md) for your places, such as a site or
   a server room.
3. [Set up alerts](alert-channels.md), if you manage settings.
4. [Invite your team](users-and-roles.md), if you manage users.

A step is checked off when it is done, and the card goes away with the last
one. **Hide** puts it away sooner, for you only. People who cannot add
devices do not see it.
