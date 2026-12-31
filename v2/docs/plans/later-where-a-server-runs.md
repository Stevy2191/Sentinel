# Later: where a server runs

**W2 to W6 are built** (see [the developer notes](../dev/where-a-host-runs.md)); W1 and W7 are open. Written and
approved 2026-12-31, with these page designs:
[a server's page](../mockups/later/runs-at-host.png), [the problem](../mockups/later/runs-at-problem.png),
[the Hosts list](../mockups/later/runs-at-list.png).

## Why

Two sites can share one network. A server that fails over from HQ to the recovery site then
keeps its address, answers again after a short gap, and still stands in the folder of HQ.
Sentinel shows it as up and says nothing of the move. Nobody knows that the recovery
site carries the load, or that a server never went back.

## What people see

- **A mark, "Running at Recovery site"**, beside the name of the host, in the Hosts list and
  in the details on the map. (Find a device shows the switch it is on anyway.) Always the name of the site, in no case "DR": which site is the
  spare one is nobody's business but theirs.
- **A card, "Where it runs"**, on the host's page: where now and since when, where usually, on which
  switch and port it is seen, and the moves before.
- **One problem for all that moved** from one site to another, "3 servers of HQ are running at
  Recovery site", with the list. It ends when the last is back. A server that follows later is added to it
  and in its timeline, without another message.
- **A filter** in the Hosts list: running at another site.

The folder never changes by itself. It says where a server belongs, and with it who may see
it, who is told and which rules count.

## For everyone who sets up Sentinel

There is nothing to set up.

| Who | What happens |
| --- | --- |
| One site, or none | Nothing shows, no card and no setting that matters |
| Several sites, each with networks of its own | Nothing: a server there cannot move and keep its address |
| Several sites with a shared network, switches read over SNMP at both | It works by itself |
| The same, but the switches of one site cannot be read | See "When Sentinel cannot tell" |
| Servers that move between sites every day | **Tell when it runs at another site** is turned off for the folder or the host. The mark stays |

The setting is one of the inherited ones (Thresholds and settings). It is **Servers only** at first (hosts whose category
is Servers), or **Every host**, or **No**. Laptops, phones and printers move all the time.

## How Sentinel knows

### 1. The switches (first)

What B1 and F1 of phase 4 read already: MAC tables of switches and ARP tables of routers,
every five minutes. No new question is asked of any device.

1. **The address comes first, then the MAC address.** A host is found by the MAC address that a router has
   for its address now, or by those that its agent reports. So a machine that gets a new
   network card on the way is found too (see "Does a machine keep its MAC address?").
2. **The closest port** that has it, as in Find a device (`connections::place`).
3. **The site of that switch** is where it runs: the nearest folder above it that is a site.
4. **A port that leads to another site says nothing about its own site.** It is known by a link to a
   device there, or by a circuit with `leads_to`. The server is then at the far end.

### 2. The hypervisor (with phase 5, G3 and G4)

Nutanix and Proxmox say on which cluster and node a machine runs. A cluster or node is a host
in a folder, so it has a site. This answer is exact, comes within a minute or so, and wins over
the switches as long as it is fresh. It also covers what switches cannot: sites joined by a
router, where the server gets another address.

- Nutanix is asked through Prism Central (phase 5, choice 4). One that ran only at the site that
  failed cannot answer; then the switches count again. Clusters at both sites with a Prism Central
  each are two sources, and the one that says "powered on" wins.
- Not relied on: Nutanix's own list of failovers. Users
  [report](https://next.nutanix.com/nutanix-disaster-recovery-29/v4-api-missing-recovery-plans-and-recovery-plan-jobs-45147)
  (December 2025) that v4 of its API has no recovery plans or their jobs. Check again in G3.

## Does a machine keep its MAC address?

It decides how well the switches can tell, so the plan does not depend on the answer.

| Case | MAC address |
| --- | --- |
| Live migration, or a restart on another node of the same cluster | The same: the machine's settings go along |
| Proxmox, restored from a backup | The same, unless "Unique" is ticked, which is [off at first](https://lists.proxmox.com/pipermail/pve-devel/2019-April/036428.html) |
| Nutanix, recovered at another cluster | **Not settled.** Its documents could not be read from here. An [answer in its forum](https://next.nutanix.com/ahv-virtualization-27/regarding-restoring-linux-ip-it-becomes-different-from-the-original-45178) says that a restore in place keeps it and one elsewhere gets a new one. W1 looks at a real failover |

A new MAC address costs a few minutes at most, until the router has learned it.

## No false alarms

MAC tables can point elsewhere for a while; that is why a found parent now stays until it is
certain that it changed. The same care here. A server has moved only when **all** of this holds:

- **It was seen at its own site before.** A host in the wrong folder never moved. It is shown
  once, quietly: "Always seen at Annex. Move it to that folder?"
- **Two full readings in a row**, at least five minutes apart, have it at the same other site.
- **It is on a port there**, not only on one that leads on to more switches. A port with many stations counts when no
  switch is known on it: that is how the port of a hypervisor looks.
- **Its own site no longer has it** on a port in tables read after the move, or the switches there do not answer.
  A test failover makes a second copy in a closed network while the real server runs on: that is no move.
- **It answers.** A server that is down is not running anywhere; it is just down.
- **Its MAC address is that of one host only.** Addresses that a pair shares say nothing.

The same rules hold for the way back. So people hear of a move after about 10 to 15 minutes; with
the hypervisor, after about two. "Since" is the time of the first sighting, not of the message.

A server that changes sites more than four times a day opens no new problem each time: the
open one stays until it has been in one place for an hour.

### When Sentinel cannot tell

The card says so, and why: "No switch at Recovery site can be read over SNMP." No mark and no problem.
Known gaps: a switch at the other site that is only pinged, virtual switches between the server and the
first real one that carry a tunnel to the other site (VXLAN, OTV), and sites joined by a router.

## Telling people

- **High**, so that the action that is there from the start tells it. It can be changed.
- **A planned failover** gets a planned downtime, as any work: the mark shows, nobody is told.
- **Short gaps do not hide it.** The server's own outage, if it was long enough to be a problem, is a
  problem of its own and ends when it answers.
- Tickets, on-call and rules work as for every problem.

The problem belongs to a group for each pair of sites, kept as redundancy groups are: it needs a
check on some host, so it sits on the first server that moved and stays there until the last is back.
People see only the servers in their own folders; the count is of those.

## A server that is away must still alert

Found while planning, and worse than the missing mark. When HQ is down as a whole, everything in its
folder counts as cut off and stays quiet (`host_cut_off`, `site_cut_off`). A server that runs at the
recovery site is up, so all is well, until **it fails there: Sentinel would call it unreachable
because of HQ and tell nobody.** So while a server is away:

- the cut-off of its home site and its parents there do not count;
- the switch it is seen on at the other site is its parent instead, and that site's cut-off counts;
- nothing is written over: when it is back, what counted before counts again.

W3 has a test that repeats exactly this. It ships in the same release as the mark.

Sentinel can only see any of it while it runs and reaches the other site. Help says so: if Sentinel runs at
the site that fails, it has to fail over too, and `sentinel_place` follows it.

## Tasks

W2 to W6 are one pull request, as the mark must not come without W3. Migrations 0270 to 0279; 0270 is used.

| ID | Task | Needs | Size | Status |
| --- | --- | --- | --- | --- |
| W1 | Try it on real switches: record the tables of both sites before, during and after one real move (scrubbed), and note whether the MAC address stays. Without a chance for that, simulated devices only, and Help says that it was not tried | none | S | todo |
| W2 | Where a host runs: the rules above as a module without a database, a table of stays that outlives the 30 days of `mac_stays`, looked at after each reading. Tests: a move and back, a new MAC address, a test copy, an unreadable switch, a wrong folder, a table that points elsewhere for one reading, one site only | none | M | done |
| W3 | Away and cut off: `host_cut_off`, `site_cut_off` and `root_problem` follow the server | W2 | M | done |
| W4 | Pages: mark, card, filter, the quiet hint about a wrong folder; "Where it runs" in the API and for AI assistants | W2 | M | done |
| W5 | The problem for each pair of sites, its page, the setting, message texts | W2, W3 | M | done |
| W6 | Help article "When a server runs at another site", developer notes, demo data, browser tests | W4, W5 | S | done |
| W7 | The hypervisor as the better source | phase 5 G4, W2 | S | todo |

W2 to W6 need nothing from phase 5. **Done when** three simulated servers move from one site to another and back: one
message each way, none for a test copy, and one of them that fails while away and its home site is down is told.

## Not in it

- Starting or steering a failover. Sentinel only watches.
- Telling a failover from a move by hand. Both look the same on the network.
- Changing the folder by itself.
- Guessing from ping times or traceroute: sites a few miles apart look the same, and a slow line looks like a move.
