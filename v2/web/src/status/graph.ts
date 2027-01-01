import { bytes, uptime } from '../system/health'
import type { GraphSeries } from './types'

const NAMES: Record<string, string> = {
  rtt_avg: 'Round trip',
  rtt_median: 'Typical round trip',
  rtt_min: 'Fastest round trip',
  rtt_max: 'Slowest round trip',
  loss: 'Packet loss',
  days_left: 'Days left',
  db_size_bytes: 'Database size',
  cpu_pct: 'CPU',
  memory_pct: 'Memory',
  disk_used_pct: 'Disk used',
  disk_free_bytes: 'Disk free',
  load_1m: 'Load, 1 minute',
  storage_pct: 'Storage',
  ups_load: 'Load',
  part_state: 'Parts',
  fan_speed: 'Fan speed',
  supply_pct: 'Supplies',
  page_count: 'Pages printed',
  printer_state: 'Printer',
  tunnel_state: 'VPN tunnel',
  tunnel_in: 'In through the tunnel',
  tunnel_out: 'Out through the tunnel',
  tunnel_gateway: 'Other end',
  tunnel_local: 'This end',
  tunnel_networks: 'Networks behind it',
  sla_state: 'IP SLA',
  sla_rtt: 'Time',
  sla_jitter: 'Jitter',
  sla_loss_pct: 'Lost',
  sla_mos: 'Call quality',
  sla_kind: 'What it does',
  sla_target: 'Goes to',
  sla_every: 'Every, in seconds',
  qos_dropped_pct: 'Dropped',
  qos_offered: 'Traffic of the class',
  qos_port: 'Port',
  qos_way: 'Way',
  qos_class: 'QoS class',
  cpu_pct_highest: 'CPU, highest of the minute',
  cpu_core_pct: 'CPU core',
  cpu_iowait_pct: 'CPU waiting for a disk',
  cpu_steal_pct: 'CPU taken by the hypervisor',
  load_1: 'Load, 1 minute',
  load_5: 'Load, 5 minutes',
  load_15: 'Load, 15 minutes',
  swap_pct: 'Swap',
  storage_total: 'Storage, size',
  storage_inodes_pct: 'File count',
  disk_read: 'Disk, read',
  disk_write: 'Disk, written',
  disk_busy_pct: 'Disk, busy',
  raid_state: 'RAID',
  network_in: 'Network in',
  network_out: 'Network out',
  service_state: 'Service',
  services_trouble: 'Services that should run and do not',
  container_state: 'Container',
  containers_trouble: 'Containers in trouble',
  container_cpu_pct: 'Container, CPU',
  container_memory: 'Container, memory',
  container_restarts: 'Container, restarts',
  container_health: 'Container, health',
  container_uptime: 'Container, up for',
  container_image: 'Container, image',
  container_image_age: 'Container, age of the image',
  container_ports: 'Container, ports',
  container_address: 'Container, IP address',
  container_in: 'Container, network in',
  container_out: 'Container, network out',
  container_read: 'Container, disk read',
  container_written: 'Container, disk written',
  listening_port: 'Open port',
  job_state: 'Scheduled job',
  job_age: 'Scheduled job, last began',
  program_count: 'Programs with a name',
  program_cpu_pct: 'Program, CPU',
  program_memory: 'Program, memory',
  log_state: 'Log file',
  log_lines: 'Lines found in a log',
  log_warning_age: 'Log, last warning',
  log_critical_age: 'Log, last critical line',
  updates_state: 'Updates, the last look',
  updates_waiting: 'Updates that wait',
  updates_security: 'Security updates that wait',
  updates_security_age: 'Oldest security update, known for',
  updates_looked_age: 'The server last asked for updates',
  updates_names: 'Updates that wait, by name',
  restart_needed: 'Restart needed',
  script_check: 'Check of a script',
  script_state: 'Script',
  file_state: 'File or folder',
  file_count: 'Files',
  file_total: 'Size of all files',
  file_newest: 'Newest file',
  file_age: 'Newest file, age',
  file_size: 'Newest file, size',
  media_version: 'Media server, version',
  media_uptime: 'Media server, up for',
  media_restart_needed: 'Restart needed',
  media_part_state: 'Media server',
  media_part_ms: 'Answers in',
  media_parts_down: 'Database and Redis',
  media_errors: 'Errors in 24 hours',
  media_warnings: 'Warnings in 24 hours',
  media_cpu_pct: 'Media server, CPU',
  media_load_1: 'Media server, load',
  media_memory_pct: 'Media server, memory',
  media_memory_used: 'Media server, memory used',
  media_memory_total: 'Media server, memory size',
  media_storage_pct: 'Space used',
  media_storage_used: 'Space used, bytes',
  media_storage_total: 'Space, size',
  media_gpu_pct: 'GPU',
  media_streams: 'Streams',
  media_converted: 'Converted streams',
  media_bandwidth: 'Bandwidth sent',
  media_bandwidth_5m: 'Bandwidth sent, 5 min average',
  media_node_state: 'Node',
  media_node_jobs: 'Node, jobs',
  media_titles: 'Titles',
  media_added: 'New titles in 30 days',
  media_users: 'Users',
  media_playback_problems: 'Playback problems',
  media_playback_problems_month: 'Playback problems in 30 days',
  virt_quorum: 'Quorum',
  virt_nodes: 'Nodes online',
  virt_ceph: 'Ceph',
  virt_ha: 'High availability',
  virt_backups: 'Backups',
  virt_no_backup_job: 'Machines without a backup job',
  virt_storage_pct: 'Storage used',
  virt_storage_state: 'Storage reachable',
  virt_pool_state: 'ZFS pool',
  virt_node_state: 'Node online',
  virt_node_cpu_pct: 'Node, CPU',
  virt_node_memory_pct: 'Node, memory',
  virt_node_disk_pct: 'Node, system disk',
  virt_node_updates: 'Node, updates',
  virt_node_uptime: 'Node, up for',
  virt_vm_state: 'Machine running',
  virt_vm_cpu_pct: 'Machine, CPU',
  virt_vm_memory_pct: 'Machine, memory',
  virt_vm_disk_pct: 'Machine, disk',
  virt_vm_backup: 'Last backup',
  signed_in_users: 'People signed in',
  agent_cpu: 'CPU of the agent',
  agent_memory: 'Memory of the agent',
  agent_waiting: 'Reports waiting on the host',
  'port.in': 'In',
  'port.out': 'Out',
  'port.in_used': 'In, share of its speed',
  'port.out_used': 'Out, share of its speed',
  'port.in_errors': 'Errors in',
  'port.out_errors': 'Errors out',
  'port.in_discards': 'Discards in',
  'port.out_discards': 'Discards out',
  'port.errors': 'Errors',
  'port.discards': 'Discards',
  'port.err_symbol': 'Symbol errors',
  'port.err_crc': 'CRC errors',
  'port.err_short': 'Too short',
  'port.err_long': 'Too long',
  'port.err_late': 'Late collisions',
  'port.err_inside': 'Lost in the switch',
  'port.err_other': 'Other errors',
  'port.in_unicast': 'Packets in',
  'port.out_unicast': 'Packets out',
  'port.in_multicast': 'Multicast in',
  'port.out_multicast': 'Multicast out',
  'port.in_broadcast': 'Broadcast in',
  'port.out_broadcast': 'Broadcast out',
  'port.light_in': 'Light in',
  'port.light_out': 'Light out',
  'port.optic_temp': 'Temperature of the optic',
  'port.poe_power': 'Power over Ethernet',
}

/** `response_time` -> "Response time". */
export function metricName(s: Pick<GraphSeries, 'metric' | 'instance'>): string {
  const words = s.metric.replaceAll('_', ' ')
  const name = NAMES[s.metric] ?? words.charAt(0).toUpperCase() + words.slice(1)
  // The instance of a port is a number of ours that says nothing to people.
  return s.instance && !s.metric.startsWith('port.') ? `${name} (${s.instance})` : name
}

export function formatValue(v: number, unit: string): string {
  // Plus 0: a clock that is off by a hair would be "-0 s".
  return withUnit((Math.abs(v) >= 100 ? Math.round(v) : Math.round(v * 10) / 10) + 0, unit)
}

/** A number as it is, such as a step of an axis. */
export function withUnit(n: number, unit: string): string {
  if (unit === 'B') return bytes(n)
  if (unit === 'B/s') return `${bytes(n)}/s`
  if (unit === 'bps') return bits(n)
  if (unit === 's' && n >= 3600) return uptime(n)
  const text = n.toLocaleString('en-US')
  if (unit === 'C') return `${text} °C`
  if (unit === '/s') return `${text}/s`
  return unit === '%' ? `${text}%` : unit ? `${text} ${unit}` : text
}

const BITS = ['b/s', 'kb/s', 'Mb/s', 'Gb/s', 'Tb/s']
const AMOUNTS = ['B', 'kB', 'MB', 'GB', 'TB', 'PB']

function inThousands(n: number, units: string[]): string {
  let unit = 0
  let size = Math.abs(n)
  // 999_999 would show as "1000 kb/s".
  while (size >= 999.5 && unit < units.length - 1) {
    size /= 1000
    unit++
  }
  const digits = unit === 0 || size >= 99.95 ? 0 : size >= 9.995 ? 1 : 2
  return `${n < 0 ? '-' : ''}${Number(size.toFixed(digits))} ${units[unit]}`
}

/** 1_240_000 -> "1.24 Mb/s", as network people count: in thousands. */
export const bits = (n: number) => inThousands(n, BITS)

/** Bytes that went over a line: 1_240_000 -> "1.24 MB", as providers count. */
export const amount = (n: number) => inThousands(n, AMOUNTS)

export interface Plot {
  /** SVG path; broken where nothing was measured. */
  line: string
  low: number
  high: number
  last: number
  /** Pixels, for the point under the mouse. */
  xy: Array<[x: number, y: number]>
}

/** How many readings before and after tell what is usual at a moment. */
const NEAR = 5

/** Which readings do not follow the one before, as some are missing between
 * them: more than three times what is usual there. How often something is
 * read can change on the way, such as every minute once a port has alerts and
 * every 5 minutes before. */
export function breaks(at: number[]): boolean[] {
  const steps = at.slice(1).map((t, i) => t - (at[i] ?? 0))
  const middle = (of: number[]) => [...of].sort((a, b) => a - b)[Math.floor(of.length / 2)] ?? 0
  return at.map((_, i) => {
    if (i === 0) return true
    const usual = Math.max(middle(steps.slice(Math.max(0, i - 1 - NEAR), i - 1)), middle(steps.slice(i, i + NEAR)))
    return usual > 0 && (steps[i - 1] ?? 0) > 3 * usual
  })
}

/** Fits points into a box. The y axis starts at zero, so a small wobble does
 * not look like an outage; `range` gives the axis instead. */
export function plot(points: Array<[number, number]>, from: number, to: number, width: number, height: number, range?: [low: number, high: number]): Plot | null {
  const last = points[points.length - 1]
  if (!last || to <= from) return null
  const values = points.map((p) => p[1])
  const high = Math.max(...values)
  const low = Math.min(...values)
  const [floor, ceiling] = range ?? [Math.min(0, low), high]
  const span = ceiling - floor || 1
  const xy = points.map(([at, v]): [number, number] => [
    round(((at - from) / (to - from)) * width),
    round(height - ((v - floor) / span) * height),
  ])
  const broken = breaks(points.map((p) => p[0]))
  const line = xy.map(([x, y], i) => `${broken[i] ? 'M' : 'L'}${x} ${y}`).join('')
  return { line, low, high, last: last[1], xy }
}

const round = (n: number) => Math.round(n * 10) / 10

/** Index of the point nearest to `x`. */
export function nearest(xy: Array<[number, number]>, x: number): number {
  let best = 0
  xy.forEach(([px], i) => {
    if (Math.abs(px - x) < Math.abs((xy[best]?.[0] ?? 0) - x)) best = i
  })
  return best
}
