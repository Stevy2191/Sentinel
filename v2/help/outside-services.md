# Outside services

**Monitor > Outside services** is for services that you depend on and somebody else runs:
Zoom, Webex, GitHub, your website's host, an internet provider. When one fails, it answers
the first question everybody asks: is it them or us?

Sentinel looks from two sides: at what the vendor's status page says, and at its own
checks from your network.

## Add a service

1. **+ Service**, and choose it from the list. For any other, choose
   **Another service**, enter its status page and press **Read it**. Most status pages have
   a feed that Sentinel finds by itself.
2. Tick the **parts you use**. Trouble with the others then does not count. A part has its
   group before its name. When a page only has notices, enter words such as your region, so
   that only notices with one of them count.
3. Look at **What Sentinel checks itself**: web pages to load, and addresses or names to
   ping, one on each line. A service without a status page needs at least one.
   Each page counts as working when it answers, even if it refuses programs like Sentinel,
   as Outlook does (HTTP 417). No answer, a missing page (404) or an error on their side
   (500 and up) is trouble.
4. **What needs it here** is for people, such as "Phones". **Add service**.

It becomes a [host](host-page.md) with a service for each check, so
[problems](problems.md), [alerts](alerts.md) and [downtimes](downtime.md) work as
always.

**Edit** has the same lists again, with what you chose: the **parts you use**, and for
Webex the edition and regions. A part marked **no longer on their page** was renamed or
removed by the vendor: untick it, and choose the new one. When the status page cannot be read at that
moment, your choices stay as they are. **Change its checks** leads to the web pages and
addresses that Sentinel checks itself, on the page of the host. **Take off
this page** makes it one of your own hosts again, with its checks as they are.

Outside services are kept apart from your own equipment: they are not in the lists under
**Hosts** and **Services**, on the TV wall, or in the numbers of hosts, services and
availability. The Overview counts them by themselves. Search finds them, and you can choose
them wherever you choose a host, as in a downtime or a rule.

## Them or us?

| Verdict | Means |
| --- | --- |
| ✓ All good | Nothing is wrong |
| ▲ Them | The vendor reports trouble, and our own checks fail too |
| ▲ Them, not felt here | The vendor reports trouble; our own checks are fine |
| ✕ Us | Our checks fail, their vendor reports nothing, and at least half of the other outside services fail from here too. Look at your internet line, firewall and DNS |
| Not clear | Only our checks of this one fail. Vendors often report trouble late, so look again in a few minutes |
| Not known yet | Nothing was checked yet, or the checks are off |

The verdict is worked out from these two sides; no device tells it. A failure counts once
it is [confirmed](check-scheduling.md). The more services you add, the better Sentinel can
tell "us" from "not clear".

On the [Problems](problems.md) page, the problems of outside services have a group of their
own below yours, with the verdict beside each. The red counts at the top and in the menu are
only your own; **Outside services** in the menu has its own number. When it looks like
**Us**, their problems count as your own, as it is your internet line, firewall or DNS that
needs a look. Alerts are the same for both.

Each row here shows the open problem as well, and **Acknowledge** says that you are on it.
**Copy a line for the help
desk** gives you a sentence to pass on.

## What the status page says

Sentinel asks every 2 minutes at most, or as rarely as the
[check interval](check-scheduling.md) says.

| The vendor says | State |
| --- | --- |
| Works | OK |
| Slow, partly down, in maintenance | Warning |
| Down | Critical |
| The page does not answer | Unknown: that says nothing about the service |

Some vendors only publish notices, as a news feed does. Then every notice of the last 24
hours that does not say it is resolved counts as a warning. Not every vendor writes that
clearly, so a notice can count for some hours too long.

**Microsoft 365** tells how it is only to people who sign in. Sentinel checks it from
here only. SharePoint has an address of your own: add it as a line, such as
`https://example.sharepoint.com/`. For **AWS** and **Azure**, enter your region, or trouble anywhere in the world
counts.

**Webex** has one feed for two services, so choose the **edition**: Commercial, or
Government (FedRAMP). The list then has the products of
[its status page](https://status.webex.com/commercial/status), such as Webex Calling, and
each stands for everything in it. Search to find a smaller part, such as
"Webex Calling: Voicemail". Under **Regions you use**, tick yours, so that trouble elsewhere
does not count. Webex names the region only in its notices: trouble without a notice
counts, wherever it is. **Edit** changes all of this later.

The Sentinel server must be able to reach the status pages (HTTPS). If a proxy or
firewall keeps it from them, the state stays Unknown.

## The route to a service

**View route** at the right end of a service's row shows the way from the Sentinel server to it, router by
router, like [MTR](network-tools.md) that never stops. Sentinel follows it every 10 minutes
with 10 packets for each step, and keeps it for 30 days.

- The graph is the end of the way: how long an answer takes, and what was lost.
- **⇄** marks where the route changed: a router answered that was not seen at that step
  in the 24 hours before. Routers that take turns are no change.
- Click on the graph, or on a change, for the steps at that time. **‹** and **›** go to the
  route before and after.
- Loss with **✕** goes on to the end, so it is real. Loss at one step alone is harmless:
  many routers answer only some of these packets, and pass on all others.

When a service is slow, find the first step where the time jumps and stays high, or where
the **✕** starts. That is where to look: the first steps are your network, then comes your
provider, and the last ones are the vendor's.

Some services do not answer these packets. Then the graph shows the last router that
does. **Edit** turns off **Follow the route to it**.
