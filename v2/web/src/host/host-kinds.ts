// What a host is, and what its page offers for it. Keep in step with
// HostKind in crates/sentinel-server/src/hosts.rs.
import type { Service } from '../service/service'
import type { ServiceStatus } from '../status/types'

export type HostKind = 'device' | 'network' | 'ups' | 'printer' | 'website' | 'domain' | 'certificate' | 'port' | 'dns' | 'job'

/** `site`: open the website. `desktop`: Remote Desktop. */
export type HostAction = 'check' | 'site' | 'ping' | 'traceroute' | 'ssh' | 'desktop'

export interface HostKindDef {
  kind: HostKind
  /** As in "What do you want to monitor?". */
  title: string
  actions: HostAction[]
}

/** In the order they are offered. */
export const HOST_KINDS: HostKindDef[] = [
  { kind: 'network', title: 'Network device', actions: ['check', 'ping', 'traceroute', 'ssh'] },
  { kind: 'ups', title: 'UPS', actions: ['check', 'ping', 'traceroute', 'ssh'] },
  { kind: 'printer', title: 'Printer', actions: ['check', 'ping', 'traceroute'] },
  { kind: 'device', title: 'Device on the network', actions: ['check', 'ping', 'traceroute', 'ssh', 'desktop'] },
  { kind: 'website', title: 'Website', actions: ['check', 'site', 'ping', 'traceroute'] },
  { kind: 'domain', title: 'Domain name', actions: ['check'] },
  { kind: 'certificate', title: 'Certificate', actions: ['check', 'ping', 'traceroute'] },
  { kind: 'port', title: 'Port', actions: ['check', 'ping', 'traceroute'] },
  { kind: 'dns', title: 'DNS record', actions: ['check'] },
  { kind: 'job', title: 'Backup or scheduled job', actions: ['check'] },
]

const DEVICE = HOST_KINDS.find((k) => k.kind === 'device') as HostKindDef

/** A kind this page does not know yet is treated as a device. */
export const hostKind = (kind: string): HostKindDef => HOST_KINDS.find((k) => k.kind === kind) ?? DEVICE

/** What fits the host. Sentinel cannot make a job report in, so with nothing
 * else to check there is nothing to run. */
export function actionsOf(host: { kind: HostKind; check_mode: string }, services: Array<Pick<ServiceStatus, 'kind'>> | undefined): HostAction[] {
  const waits = host.check_mode === 'none' && !!services?.length && services.every((s) => s.kind === 'push')
  return hostKind(host.kind).actions.filter((a) => a !== 'check' || !waits)
}

/** Settings that only mean something for a device. */
const DEVICE_SETTINGS = ['agent.report_interval_seconds', 'web.link', 'snmp.credentials', 'snmp.port', 'ssh.credentials', 'ssh.port', 'ssh.old_encryption', 'config.backup', 'config.system', 'site.tell_moved']

/** Something with an address of its own, and not only a service. */
export const isDevice = (kind: HostKind) => kind === 'device' || kind === 'network' || kind === 'ups' || kind === 'printer'

/** Those that are asked over SNMP what they are when they are added. */
export const readsSnmp = (kind: HostKind) => isDevice(kind) && kind !== 'device'

export const settingFits = (kind: HostKind, key: string) => isDevice(kind) || !DEVICE_SETTINGS.includes(key)

/** The page a website host is about: that of its first web check. */
export function siteUrl(host: { address: string | null; dns_name: string | null }, services: Array<Pick<Service, 'kind' | 'params'>>): string | null {
  const url = services.find((s) => s.kind === 'http')?.params.url
  const at = host.dns_name ?? host.address
  const base = at ? `https://${at.includes(':') ? `[${at}]` : at}/` : undefined
  try {
    const { protocol, href } = new URL(typeof url === 'string' ? url : '/', base)
    return protocol === 'https:' || protocol === 'http:' ? href : null
  } catch {
    return null
  }
}
