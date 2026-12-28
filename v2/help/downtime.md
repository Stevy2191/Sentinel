# Downtime

Plan a **downtime** before you work on something: an update, a switch
swap, a power cut. Sentinel keeps checking meanwhile, but **tells nobody**
about problems.

## What a downtime can be for

- a **host**, with all its services
- one **service**
- a **folder** or site, with everything below it
- a **tag**, such as Role: core
- a [host group](host-groups.md)

You can combine them. A host that joins the folder, tag or group while the
downtime goes on is in it within 15 seconds; one that leaves is out.

Every downtime has a start, an end and a **reason**, and shows who planned
it. It can last a year at most.

## Plan one

1. Open **Downtimes** and choose **Schedule downtime**. Or choose **Plan
   downtime** on a host, a service or a problem: what it applies to is
   filled in then. For several problems, select them in the list first and
   open **More**.
2. Say why, and choose what it applies to.
3. Set the start and the end, then **Save**. A start that is already past
   means now.

**Downtimes** lists what goes on now and what comes next; **Show: past** has
the rest. Choose one to see the hosts it covers, change it or end it.

**Calendar** shows a month at a time, past and to come. Below the list is
what downtime held back in the past 30 days.

## Downtime that comes back

For work at a fixed time, such as patching or a nightly backup, a downtime
can repeat. Choose how often under **Repeat** when you schedule it:

- **daily**
- **weekly**, on the days you choose
- **monthly** on a weekday, such as the 2nd Tuesday or the last Sunday

It is one row in the list, with its next time. Choose it to see the times to
come, and to skip one, change it or end it.

It has a start and an end time, in a time zone, and can stop after a last
day. 22:00 stays 22:00 when daylight saving time begins or ends. An end that
is earlier than the start is on the next day.

- **Skip one time** without changing the rest, and take that back later.
- **Change** it, and every coming downtime follows. One that goes on right
  now stays as it is.
- **End** it, and it does not come back. One that goes on right now ends at
  its usual time, unless you end it too.

## What happens meanwhile

- Checks go on, and states and problems change as usual. Lists show what is
  in downtime.
- Nobody is told about a new problem.
- [Problems](problems.md) lists it with "In downtime until", but the counts in
  the top bar and the menu leave it out, and the [Overview](overview.md) stays
  green. Hosts and Services still show it as down, marked **Planned**.
- A problem that opened in downtime is marked. It does not count against
  availability in reports.

## When it ends

A problem that is **still open when the downtime ends is told then**, so a
server that did not come back is not forgotten. Problems that were over
before the end are never told.

You can move the end, change the reason or what it is for, and **end it
early**. Ending one that has not begun cancels it. Past downtimes stay in
the list.

## Downtime or something else?

| You want to | Use |
| --- | --- |
| Work on something for a while | Downtime |
| Stop checking a host or service for now | [Pause](hosts.md) |
| Silence one problem that is already open | Suppress, on the problem |

## Who can plan one

You need the **Work on problems** permission on everything the downtime is
for. People limited to some sites can plan it for hosts, services and
folders in those sites; tags and host groups can span sites, so those need
access to every site.

For scripts: `POST /api/v2/downtimes` for one, `POST
/api/v2/downtimes/series` for one that comes back, and `GET
/api/v2/downtimes/calendar`; see [the API](api.md).
