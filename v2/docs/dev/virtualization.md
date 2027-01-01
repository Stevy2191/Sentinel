# Virtualization

Sentinel asks a hypervisor how it is (phase 5, G1, G2, G4, G5 and I6). One round of requests answers all the
checks of a cluster: its own, and those of the hosts that are its nodes and machines. Proxmox VE is the
first. Sentinel only reads.

**Not yet tried on a real Proxmox.** The requests and answers follow its documentation and the types that are
published with it. `crates/sentinel-virt/made-up` is made up.

| Where | What |
| --- | --- |
| `crates/sentinel-virt` | Asks. One file for each hypervisor (`proxmox.rs`); `http.rs` has the limits, `tls.rs` the certificates. No database |
| `crates/sentinel-profiles/profiles/proxmox.yaml` | What is worth watching, and the levels |
| `sentinel-store/src/virt.rs`, migration 0300 | What is known, and which hosts nodes and machines are |
| `sentinel-server/src/virt/mod.rs` | `VirtCollector`: one round |
| `sentinel-server/src/virt/round.rs` | Asks who switched a machine off; keeps what was said |
| `sentinel-server/src/virt/said.rs` | From what is known to values and words of each host |
| `sentinel-server/src/api/virt.rs` | Looking, adding, matching; the lists |
| `web/src/pages/Virtualization.tsx`, `AddHypervisor.tsx`, `web/src/virt/` | The pages, and the card **Runs on** |

## Another hypervisor

Everything after `sentinel-virt` uses its `Now` and `Slow`, and does not know Proxmox. A new one (Nutanix is next,
G3) needs: a value of `App`, a file with `about`, `now`, `slow` and `stopped_by`, a profile with
`- virt: <app>`, and an entry in `APPS` (`web/src/virt/virt.ts`).

## Checks

All are services of the kind `virt`:

- `{"part": "answers", "app": "proxmox", "url": "https://…", "token_id": "…", "fingerprint": "…"}` with the sealed
  secret `token`. It is on the host that stands for the cluster; a node in no cluster is that host itself.
- `{"part": "health", "metric": "virt_quorum", "instance": ""}`: one value. Metrics with `virt_vm_` are of a machine, all
  others of a cluster or a node. That is how a host that is both (a node in a virtual machine) keeps them apart.

In the schedule there is one entry, that of the first check; the checks of the other hosts are in `DeviceSpec::others`. Which cluster
answers for a host is in the view `virt_members`, and the view `service_links` makes them depend on the first
check. When that goes, or its host, `Services::remove_virt_checks` removes all that only it answered.

| Metric | Instance | Of |
| --- | --- | --- |
| `virt_quorum`, `virt_nodes`, `virt_ceph`, `virt_ha`, `virt_backups`, `virt_no_backup_job` | | Cluster, words |
| `virt_storage_pct`, `virt_storage_state` | Storage | Cluster when all nodes share it, or a node |
| `virt_pool_state` | ZFS pool | Node |
| `virt_node_state`, `virt_node_updates` | | Node, words |
| `virt_node_cpu_pct`, `_memory_pct`, `_disk_pct`, `virt_node_uptime` | | Node |
| `virt_vm_state`, `virt_vm_backup` | | Machine, words |
| `virt_vm_cpu_pct`, `_memory_pct`, `_disk_pct` | | Machine; the disk only of a container |

One problem is enough: the cluster leaves out nodes and backups that have a check on their own host
(`said::Watched`).

## One round

1. `now`: `/cluster/resources`, `/cluster/status`, high availability and Ceph. If the address that was entered is
   quiet, the addresses of the other nodes are tried.
2. Every 10 minutes `slow`: versions, updates, ZFS, certificates, backup logs, and who the machines are
   (settings, and the guest agent for addresses). 200 machines at a time; the next round goes on.
3. For a machine that is off and ran before: who stopped it (`/nodes/{node}/tasks`). A task of a person gives `person`, a lock
   `backup`, and no task `itself`, which is a problem.
4. `store::virt` keeps it, then `link`, then `connections::parents::by_hypervisor`.

What did not come is Unknown and never gone. A machine is deleted after three rounds without it, and not when all vanish
at once: then the token lost its rights.

## Which host a machine is

`store::virt::link`, in this order: the hardware UUID that the agent reports (`agents.machine_uuid`, either byte
order); a MAC address that only one host has; name and address together. More than one candidate is none. With only a name or an address `same_id` is
set, and a person decides. What a person ruled out is in `not_same`.

`POST /virtualization/test` and `POST /virtualization` use the same code: the first does it all in a transaction that is rolled back.

## Security

- The token goes only over HTTPS, and never to a redirect. A certificate that no authority vouches for is refused before the token is sent,
  until a person accepted its SHA-256 fingerprint. Certificates of the other nodes are read over a connection that is trusted.
- Another address, token ID or fingerprint needs the secret again (`same_server`).
- What the cluster says is untrusted: names are cleaned and cut, answers stop at 16 MiB, and counts have limits.
- Adding needs *Edit inventory*. Hosts outside a person's sites show as "In another site".

## Trying it

`node web/e2e/proxmox-server.ts 8006` is a small cluster that is made up. The tests: `crates/sentinel-virt`,
`crates/sentinel-server/tests/virt.rs` and `web/e2e/virtualization.changes.spec.ts`.
