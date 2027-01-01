// Hypervisors: clusters, their nodes and machines. The server part:
// crates/sentinel-server/src/virt and api/virt.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { HostState, ServiceState } from '../status/states'

export interface VirtApp {
  id: string
  /** As in "Add Proxmox". */
  name: string
  example: string
}

/** Those that Sentinel can read, in the order they are offered. */
export const APPS: [VirtApp, ...VirtApp[]] = [{ id: 'proxmox', name: 'Proxmox', example: 'https://pve-01.example.org:8006' }]

/** A host in Sentinel, as far as a list needs it. */
export interface HostRef {
  id: number
  name: string
  state: HostState | null
}

export interface VirtNode {
  id: number
  name: string
  /** `null` while it is not in Sentinel. */
  host: HostRef | null
  /** It is a host that this person may not see. */
  hidden: boolean
  /** Only the name or the address is the same, so a person decides. */
  same: HostRef | null
  online: boolean
  cpu_pct: number | null
  cpus: number | null
  memory_used: number | null
  memory_total: number | null
  /** Its own disk. */
  disk_used: number | null
  disk_total: number | null
  uptime: number | null
  version: string | null
  running: number
  machines: number
  /** Waiting; `null` when the account may not read them. */
  updates: number | null
}

export interface VirtStorage {
  id: number
  name: string
  /** `null`: every node has it. */
  node: string | null
  /** As people read it, such as `NFS`. */
  kind: string
  active: boolean
  used: number | null
  total: number | null
  /** What a ZFS pool says of itself, such as `ONLINE`. */
  health: string | null
  /** The check that watches it. */
  service_id: number | null
  state: ServiceState | null
}

export interface VirtCluster {
  /** The host that stands for it. */
  id: number
  name: string
  /** One node that is in no cluster. */
  single: boolean
  app: string
  app_name: string
  version: string | null
  url: string
  /** The check of whether it answers. */
  service_id: number
  state: ServiceState
  output: string
  read_at: number | null
  /** More than half of the nodes are there; `null` without a cluster. */
  quorum: boolean | null
  /** Such as `HEALTH_OK`; `null` without Ceph. */
  ceph: string | null
  nodes: VirtNode[]
  storages: VirtStorage[]
  /** Machines that no backup job covers; `null` when it did not say. */
  not_backed_up: number | null
}

export type MachineStatus = 'running' | 'stopped' | 'paused' | 'unknown'

export interface Machine {
  id: number
  cluster: { id: number; name: string }
  vmid: number
  name: string
  kind: 'vm' | 'container'
  node: string
  status: MachineStatus
  cpu_pct: number | null
  cpus: number | null
  memory_used: number | null
  memory_total: number | null
  disk_total: number | null
  uptime: number | null
  addresses: string[]
  tags: string[]
  /** High availability starts it on another node. */
  ha: boolean
  backup: { at: number; ok: boolean } | null
  /** A backup job covers it; `null` when it did not say. */
  covered: boolean | null
  host: HostRef | null
  /** It is a host that this person may not see. */
  hidden: boolean
  /** Only the name or address is the same, so a person decides. */
  same: (HostRef & { by: 'name' | 'address' }) | null
  ignored: boolean
  /** Not there any more (Unix seconds). */
  gone_at: number | null
}

export const useClusters = () => useQuery({ queryKey: ['virt', 'clusters'], queryFn: ({ signal }) => api<VirtCluster[]>('GET', '/virtualization', undefined, signal), meta: LIVE })

export const useMachines = () => useQuery({ queryKey: ['virt', 'machines'], queryFn: ({ signal }) => api<Machine[]>('GET', '/virtualization/machines', undefined, signal), meta: LIVE })

export const STATUS = {
  running: { word: 'Running', chip: 'ok', icon: '✓' },
  stopped: { word: 'Off', chip: 'plain', icon: '○' },
  paused: { word: 'Paused', chip: 'warn', icon: '▲' },
  unknown: { word: 'Unknown', chip: 'plain', icon: '?' },
} as const

/** Where a machine stands with the hosts in Sentinel. */
export type Standing = 'here' | 'same' | 'new' | 'ignored'

export const standing = (m: Machine): Standing => (m.host || m.hidden ? 'here' : m.ignored ? 'ignored' : m.same ? 'same' : 'new')

export const STANDINGS: Record<Standing, { name: string; order: number }> = {
  same: { name: 'Is it the same?', order: 0 },
  new: { name: 'Not in Sentinel', order: 1 },
  here: { name: 'In Sentinel', order: 2 },
  ignored: { name: 'Ignored', order: 3 },
}

export const KIND = { vm: 'VM', container: 'Container' } as const

export const pct = (used: number | null, total: number | null): number | null => (used !== null && total ? (100 * used) / total : null)

/** A host that is a machine. */
export type MachineOfHost = Machine & {
  node_host: HostRef | null
  /** On this node (Unix seconds). */
  since: number | null
  /** The newest first. */
  moves: Array<{ at: number; from: string; to: string }>
}

/** A host that is a node. */
export interface NodeOfHost {
  name: string
  cluster: { id: number; name: string }
  machines: Array<Pick<Machine, 'id' | 'name' | 'status' | 'ha' | 'host'>>
}

export interface HostVirt {
  machine: MachineOfHost | null
  node: NodeOfHost | null
}

export const useHostVirt = (host: number) => useQuery({ queryKey: ['host', host, 'virtualization'], queryFn: ({ signal }) => api<HostVirt>('GET', `/hosts/${host}/virtualization`, undefined, signal), meta: LIVE })

/** What `/virtualization/test` found. */
export interface VirtFound {
  ok: boolean
  message: string
  /** One that nobody vouches for: a person compares it. */
  certificate: { fingerprint: string; subject: string; ends_at: number } | null
  name: string
  single: boolean
  version: string | null
  /** The token can change things too. */
  can_change: boolean
  nodes: number
  machines: number
  /** Nodes and machines that are hosts already. */
  here: number
  /** Only the name or address is the same. */
  same: number
  fresh: number
  /** The host that a single node may be: a person decides before it is added. */
  node_same: HostRef | null
}
