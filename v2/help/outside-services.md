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
2. Tick the **parts you use**. Trouble with the others then does not count. When a page
   only has notices, enter words such as your region, so that only notices with one of them
   count.
3. Look at **What Sentinel checks itself**: web pages to load, and addresses or names to
   ping, one on each line. A service without a status page needs at least one.
4. **What needs it here** is for people, such as "Phones". **Add service**.

It becomes a [host](host-page.md) with a service for each check, so
[problems](problems.md), [alerts](alerts.md) and [downtimes](downtime.md) work as
always. Change its checks on the page of that host. **Edit** has the rest, and **Take off
this page** leaves the host and its checks as they are.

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

A problem of a service that is **Them** has the mark **▲ Likely outside** on the
Problems page, so nobody looks for a fault in your own network. **Copy a line for the help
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
here only. For **AWS** and **Azure**, enter your region, or trouble anywhere in the world
counts.

The Sentinel server must be able to reach the status pages (HTTPS). If a proxy or
firewall keeps it from them, the state stays Unknown.
