# Virtualization

Sentinel reads Proxmox VE: the cluster and its nodes, every virtual machine and container, storage,
ZFS pools and backups. Nothing is installed on it, and Sentinel only reads.

## Make an account that can only read

In Proxmox, choose a node, then **Shell**, and paste this. In a cluster, one node is enough.

```
pveum user add sentinel@pve --comment "Sentinel, read only"
pveum acl modify / --users sentinel@pve --roles PVEAuditor
pveum user token add sentinel@pve monitoring --privsep 0
```

The last line shows the **secret** of the token once. Copy it. The **token ID** is
`sentinel@pve!monitoring`.

Use this account and not your own. A token that can also change things works, but whoever has it can
switch off your machines. Sentinel says so when you use one.

## Add it

1. In Sentinel, choose **Virtualization**, **Add a hypervisor**.
2. Enter the address as in your browser, such as `https://pve-01.example.org:8006`. Any node of a
   cluster will do. When that one is down, Sentinel asks the others.
3. Enter the token ID and the secret. Choose **Connect**.
4. Proxmox makes its certificate itself, so Sentinel shows its fingerprint and asks. Compare it with
   the one in Proxmox: choose the node, **System**, **Certificates**, and open `pve-ssl.pem`. Until you
   say it is the same, the secret is not sent.
5. Sentinel says how many nodes and machines there are, and which of them it knows. Choose a site and
   **Save**.

The cluster becomes a host, which has the checks of the cluster as a whole. A node that is in no
cluster has no second host: it gets those checks itself.

## Servers that are in Sentinel already

They are not added again. A machine is a host you have when

- the [agent](install-the-agent.md) on the host reports the same hardware ID,
- or one of its network cards is that of the host,
- or both its name and its address are the same.

When only the name or only the address is the same, Sentinel does not guess. The list **Machines**
asks **Is it the same?**, and you say yes or no. The same goes for nodes.

A host that was matched keeps its name, checks and history. Its page gets the card **Runs on**. If
Sentinel took a host for the wrong machine, choose **Not this machine?** on that card.

## Add machines

**Virtualization**, **Machines** lists all of them, those that need a decision first. Choose some and
then **Add**, or **Ignore** those that you do not want to see again. New machines show up in this list
by themselves, and nothing is added without you.

| What to watch | |
| --- | --- |
| Running | A problem when a machine stops by itself. Not when a person shut it down in Proxmox, or when Proxmox stops it for a backup |
| Ping | Needs an address. For a virtual machine Proxmox knows it only when the QEMU guest agent runs in it |
| CPU and memory | As Proxmox sees them. What a virtual machine uses inside is known better by the Sentinel agent. For a container also its disk |
| Backup | Warning when the last one failed, or is older than 8 days. Only for machines that a backup job covers |

For a machine that you had before, the same checks are on its page under **All data**.

## The checks of a cluster and its nodes

| Check | When it is a problem |
| --- | --- |
| Proxmox answers | Critical when no node does, or when the token is refused. All others wait for it, so this is one problem |
| Quorum | Critical when too few nodes are there |
| Nodes online | Critical when one is offline that is not watched as a host itself |
| Ceph | Warning or critical, as Ceph says |
| High availability | Critical when it could not keep a machine running |
| Backups | Warning when the last backup of a machine failed. Not for machines that have the check Backup |
| Machines without a backup job | Warning when there are any. Not chosen at first |
| Storage | Warning at 85 %, critical at 95 %. Also when it will be full in 7 days (warning) or 2 days (critical) at the pace of the last week |
| Storage reachable | Critical when a node cannot reach it |
| Node online | Critical when the other nodes do not see it |
| ZFS pool | Warning when it is `DEGRADED`, critical when it is worse |
| Node CPU, memory, system disk | Warning at 90 % CPU and 95 % memory for 30 minutes; disk as storage. ZFS uses a lot of memory and gives it back. Not chosen for a node that was a host before |
| Node updates, Node restarted | Not chosen at first. Updates may need more than the role PVEAuditor; then they are left out |

To change when a check warns, open it, choose **Edit** and fill in **When it is a problem**.

## When a node or a machine is down

A machine is [reached through](one-outage-one-alert.md) the node it runs on, unless you chose what it is reached
through. So when a node fails, its machines are unreachable and you hear of the node. When a
machine moves to another node, Sentinel follows it, and the card **Runs on** lists the moves.

The page of a node shows **What runs on this node**: what is down with it, and what high availability
starts on another one.

A host whose machine was shut down by a person or deleted is unreachable and not down, with the reason.

## When something does not work

| It says | Do this |
| --- | --- |
| It refused the token | The ID or the secret is wrong, or the token was deleted. Make a new one and enter it |
| The token may not read the cluster | Run the second line from above again. With `--privsep 1` the token needs the role itself |
| A certificate that nobody accepted yet | Proxmox got a new one. Open the service **Proxmox answers**, choose **Edit**, and enter the new fingerprint and the secret, after you compared it |
| It did not say: high availability | That part did not answer this time. The rest still counts |

To remove a cluster, delete the service **Proxmox answers** or its host. That removes the checks which came
from Proxmox. Your hosts stay.
