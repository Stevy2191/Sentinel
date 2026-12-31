# Lists and live updates

**Monitor > Hosts** and **Monitor > Services** list everything Sentinel
watches, with its state right now. Whatever is wrong is at the top. What
follows also goes for the [Problems](problems.md) list. What somebody else
runs is under [Outside services](outside-services.md) instead.

## What the states mean

| Host | Meaning |
| --- | --- |
| ▼ **Down** | It does not answer |
| ? **Unreachable** | It cannot be judged, because something in front of it is down |
| … **Pending** | Not checked yet |
| ✓ **Up** | It answers |
| ▲ **Up** | It answers, but a service on it is in trouble; the color says how bad |
| – **No check** | It has no host check, and no services yet |
| ⏸ **Paused**, ⊘ **Disabled** | Someone stopped its checks (see [Hosts](hosts.md)) |

The host marked **This Sentinel server** is Sentinel watching itself: see
[System health](system-health.md#sentinel-monitors-itself).

| Service | Meaning |
| --- | --- |
| ✕ **Critical** | Broken, or past its critical limit |
| ▲ **Warning** | Past its warning limit |
| ? **Unknown** | The check could not find out |
| … **Pending** | Not checked yet |
| ✓ **OK** | Fine |
| ⏸ **Paused**, ⊘ **Disabled** | Someone stopped the check (see [Services](services.md)) |

A badge with a dashed edge is not confirmed yet: Sentinel checks again
before it calls something a problem (see
[How checks are scheduled](check-scheduling.md)).

**Since** is how long it has been in this state, **Checked** when it was
last looked at. Click a host's name to see its services.

On Hosts, **Last 24 h** has a bar for each half hour, the newest on the right:

| Bar | Meaning |
| --- | --- |
| Green | Up |
| Red | Down at some time in that half hour, however short |
| Purple | Could not be reached, because something in front of it was down |
| Blue | [Planned downtime](downtime.md) |
| Gray | Paused; darker gray: not added yet |

Point at a bar, or tap it, to see the exact times. The number beside the bars
is how much of the day the host was up. Planned downtime and paused time do
not count, and neither does an outage of something in front of it. A website
without a host check is down while its page, port, DNS, ping or push check is
critical. **—** means that nothing on the host tells whether it is up, that it
is disabled, or that it is the Sentinel server.

**Kind** says what a host is: its [Role](tags-and-labels.md), such as Server,
Access switch or Printer. A host without a Role shows what it was added as,
such as Website or Device, and a server with the agent is a Server. If a kind
is wrong, change the host's Role.

**Tags** and **Labels**, two columns that are hidden to begin with, show the
first two of each. **+2** opens the
rest, with where each comes from. A filled tag was set on the host itself. One
with only an outline comes from its folder, from Sentinel or from a default.

## Finding something

- **Search** looks at names and addresses; on Hosts also at labels
  and [custom fields](custom-fields.md).
- **State**, **Kind** and **Site** narrow the list. A site includes
  everything in the folders below it.
- **Tags** shows hosts with certain [tags](tags-and-labels.md), such as
  every switch in the test environment.
- On Hosts these are all behind **Filters**, which says how many are set.
- **Group by** puts rows under headings, the group with the worst problem
  first: hosts by kind or site, services by host or site.
- Click a column's name to sort by it, again to turn the order around, and
  once more to go back to "worst first".
- **Columns** picks what the list shows, in this browser. On Hosts it is under
  **View**, with the saved views and **Export CSV**. Site, Checked, Output,
  Tags and Labels are there too.

The line under the list says how many there are in all; on Hosts the tab
**All hosts** does, with filters as in **3 of 21**. A list shows 50 at a time;
use **Next** for more.

On a phone each row is a card and the whole page scrolls. The filters,
**Columns** (on Hosts **View**) and the order (**Sort**) are behind **Filters**, which says how
many are set. Tick cards, and what you can do with them stays at the bottom of
the screen.

The filters are in the page's address. Bookmark it, or send it to a
colleague; they see the same list, limited to the sites they have access to.

## Column widths

Each value is on one line, in every list. Text that has no room ends in "…"; point at it to
read all of it.

- **Drag** the thin line beside a column's name to make the column wider or narrower. The
  columns next to it give or take the room, so a list never gets wider than the page.
- **Double-click** that line to give the whole list its usual widths again.
- With the keyboard: **Tab** to the line, then **Left** and **Right**; **Enter** gives the
  usual widths.

The widths are remembered for each list, in this browser. A phone shows cards, so there is
nothing to drag. Small tables inside cards are not all like this.

## In every list

The other lists, from [Sites](sites.md) to users, credentials and what a
[scan](discovery.md) found, work the same way:

- Click a column's name to sort by it, again to turn the order around, and
  once more for the usual order. On a phone it is **Sort**, behind **Filters**.
- The search box takes several words; a row has to have all of them.
- The filters beside it show only what differs in that list, with how many rows
  each choice has. **Group by**, where there is one, puts the rows under headings.
- What you chose is in the address, so **Back** and a bookmark bring it
  back. **Export** and buttons for a whole list take only what the filters show.

Folders and sites are in alphabetical order everywhere, with **All hosts**
first and numbers counted as numbers: "Site 9" comes before "Site 10".

## With the keyboard

| Key | Does |
| --- | --- |
| **j**, **k** | Next and previous row |
| **Enter** | Opens the row |
| **Space** | Selects it |
| **a**, **c**, **d** | In [Problems](problems.md) and on a problem: acknowledge, comment, plan downtime |
| **/** | Search |

## Doing something with the list

- Click a host's **address** to open the device's own web page in a new
  tab. Where it leads is the **Device web page** setting (see
  [Thresholds and settings](thresholds-and-settings.md)).
- **Bulk edit** changes the hosts you tick: folder, tags, labels and
  settings, after a preview. It appears above the list as soon as one is
  ticked. Tick the box at the top for the whole page, then **Select all** for everything that matches. See
  [Bulk edit and Clone host](bulk-edit-and-clone.md).
- **Export CSV** (on Hosts under **View**) downloads everything that matches, on all pages, for a
  spreadsheet. Times in the file are in UTC.

## Saved views

Filter and sort the list, open **View**, type a name such as "Critical at
HQ" and press **Save view**. It is then in that menu, for you alone. Saving
under the same name replaces it; **✕** deletes it. **Default** shows
everything again.

## The last 24 hours at a glance

Rest the pointer on a host or service, or move to it with the Tab key, for a
small graph of its last day: response time, packet loss, or whatever the
check measures. Point at the line to read a value. A break in the line means
nothing was measured then. On a phone, tap a service's name.

## Live updates

**Live** in the top bar means the list keeps itself up to date: when
something goes down, you see it within a few seconds without reloading.
Times and numbers that change with every check, such as **Checked**, are
brought up to date once a minute.
While the browser tab is in the background, updates pause; they catch up
when you come back.

**Connecting…** means the connection for live updates was lost. Lists then
load again every 30 seconds, and the connection comes back by itself. If it
always says that, a proxy between you and Sentinel may be holding the
stream back: see [Reverse proxy](reverse-proxy.md#live-updates).

## When Sentinel was updated

**Sentinel was updated. Reload** in the top bar means this page is still the
one from before an update. Finish what you are typing and save it, then click
**Reload**. Sentinel never reloads a page by itself.

Until then, a page you have not opened yet may say **Sentinel was updated**
instead of opening. **Reload** there takes you to it.
