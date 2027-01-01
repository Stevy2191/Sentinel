# The page of a problem

Click a problem in [the list](problems.md), or on a host's page, to open it.

## What it shows

| Part | What is in it |
| --- | --- |
| What happened | The host and service, what the check said, and its limits or the [trigger](triggers.md). The host's links and notes are here too, and the [runbook](your-own-articles.md) if there is one |
| Status | When it started, how long it has lasted, who is on it, who is [told](alerts.md) next (or why nobody is), its ticket, and how often it came back in the last 7 days |
| Quick actions | Check now, ping and the other actions of the host's own page |
| Graph | What the check measured. The red part is while the problem lasted |
| Timeline | Everything that happened to it, with the newest at the end |
| Symptoms | What this problem causes, such as hosts that cannot be reached. Nobody is told about [symptoms](one-outage-one-alert.md) |
| Other problems | What else was wrong on the same host in the last 7 days. It is often the cause |

There is no graph when the check measures nothing, or when the problem
started more than 27 days ago.

## Working on it

The buttons at the top do the same as [in the list](problems.md): take the
problem, change its severity or suppress it. **Open ticket** is there when
Sentinel can open one in [Zoho Desk](zoho-desk.md) and keep it up to date.
**Link existing ticket** notes the number of a ticket that you opened
yourself; Sentinel does not update or close that one.
**Close** is there only for triggers that allow closing by hand.

Write what you find under the timeline and press **Post**. You can still add
comments and a ticket after the problem is over, so the next person sees how
it was solved. Tick **This fixed it** when it did: the ticket's report quotes
it.

**Cause** is for the kind of cause, such as power or a provider. Reports
[count by it](reports.md). **Make a report** writes an
[incident report](incident-reports.md) about the problem.

You need the **Work on problems** permission for the host. Without it you
can read the page, but the buttons are not there.
