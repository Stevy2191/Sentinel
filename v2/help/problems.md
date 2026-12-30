# Problems

**Monitor > Problems** lists everything that is wrong right now, on every
host you can see: the worst first, then the newest. The top bar and the page
list show how many there are.

A problem opens when a host stops answering, when a service is **Critical** or
**Warning**, or when a [trigger](triggers.md) fires. It closes by itself when
that is over.

## What the list says

| Column | Meaning |
| --- | --- |
| Severity | How bad it is, from **Information** to **Disaster** |
| Started | When it began: the time if that was today, else the date. Rest the pointer on it for both |
| Host | Where it is |
| Problem | What is wrong, and what the check said |
| Times fired | How often it was raised while open. A high number means it comes and goes |
| Ack | Who is working on it |
| Duration | How long it has lasted |

**Columns** also offers the site and the ticket.

## Finding a problem

- **Search** looks in the host, the problem, what the check said and the
  ticket.
- **Severity** leaves out the lesser ones.
- **Show** switches between open problems, everything of the last 24 hours,
  and history. History lists every problem that is over, the newest first.
- Problems marked **Needs a fix note** are over, but their
  [ticket](zoho-desk.md) stays open until someone says what fixed them. Open
  one, write a comment and tick **This fixed it**. They come last in the list
  and are not in the count of open problems.
- **Show acknowledged** and **Show suppressed** decide whether those are in
  the list.
  Suppressed problems are left out unless you tick the box.
- **Show symptoms** adds problems that another one causes, such as the
  services of a host that is down. Without them the list has only what needs
  fixing, and says what each is the **root cause** of. See
  [One outage, one alert](one-outage-one-alert.md).
- **Show outside services** has the problems of [outside services](outside-services.md) in a
  group below your own. They are not in the red counts.

Sorting, saved views, the CSV file and live updates work as in
[every list](lists-and-live-updates.md).

## Working on problems

Click a problem to open [its own page](problem-page.md), with its graph and
everything that happened to it. Or work from the list:

Tick one or more problems. **Acknowledge selected** tells everyone that you
are on it; the list then shows your name. **More** has the rest:

| | What it does |
| --- | --- |
| Comment | Adds a note |
| Change severity | Gives it another severity, with a reason, until the check's own state changes |
| Suppress | Hides it, and tells nobody, until the time you choose |
| Stop suppressing | Shows it again |
| Take back acknowledgement | Nobody is on it any more |
| Close | Only for triggers that allow closing by hand. Other problems close when the check is OK again |

An acknowledgement lasts until the problem is over. Untick **Until the
problem is over** if you want it to end as soon as the state changes, such
as from warning to critical. Untick **Stop further alerts** if repeats and
later steps should go on until it is solved.

You can do this to many problems at once. Those it does not fit are left
alone, and Sentinel says why.

## Who can do what

Everyone who can see a host sees its problems. Working on them needs the
**Work on problems** permission for that host. Everything people do is kept
with the problem and in the [audit log](audit-log.md).

## Deleted hosts

When a host is deleted, its open problems close with the note "Host
deleted". Its past problems stay under its old name, marked **(deleted)**,
with everything that happened and who was told. Set **Show** to closed
problems to find them. The same people as before can see them. A new host
with the same name starts fresh.
