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

## What happens meanwhile

- Checks go on, and states and problems change as usual. Lists show what is
  in downtime.
- Nobody is told about a new problem.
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

For scripts: `POST /api/v2/downtimes`, see [the API](api.md).
