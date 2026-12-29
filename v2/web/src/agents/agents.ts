// Agents and the tokens that let them in. The server part:
// crates/sentinel-server/src/api/agents.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'

interface AgentHost {
  id: number
  name: string
}

export interface Agent {
  id: number
  state: 'waiting' | 'trusted' | 'revoked' | 'renew'
  reason: string
  state_since: string
  host: AgentHost | null
  /** That host was in Sentinel before the agent. */
  joined: boolean
  /** While it waits: the host it may be, and what says so. */
  may_be: { host: AgentHost; by: 'token' | 'uuid' | 'mac' | 'name_address' | 'name' | 'address' } | null
  hostname: string
  os: 'linux' | 'windows' | 'unknown'
  os_name: string
  version: string
  /** Where it connects from: behind a router the same for many. */
  address: string | null
  /** The one the server has itself. */
  own_address: string | null
  /** Of a copied machine: where the two are. */
  addresses: string[]
  /** The install token it came with. */
  token_id: number | null
  first_seen_at: string
  last_seen_at: string
  silent: boolean
  cpu_percent: number | null
  memory_bytes: number | null
  /** Reports that wait on the host. */
  waiting: number | null
  /** How it stands to the release of the agent that Sentinel has; null when that is not known. */
  update: 'current' | 'available' | 'by_hand' | 'going' | 'failed' | null
  /** Why its last update did not work. */
  update_failed: string | null
}

export interface InstallToken {
  id: number
  max_uses: number
  uses: number
  active: boolean
  expires_at: string
}

/** Just made: the only time its text is there. */
export interface NewToken extends InstallToken {
  token: string
  /** Where servers reach Sentinel. */
  address: string | null
}

/** `every`: also ask again after so many milliseconds. */
export const useAgents = (every?: number) => useQuery({ queryKey: ['agents'], queryFn: ({ signal }) => api<Agent[]>('GET', '/agents', undefined, signal), refetchInterval: every, meta: LIVE })

/** Those that Sentinel can update by itself. */
export const canUpdate = (agent: Agent) => agent.update === 'available' || agent.update === 'failed'

/** What to run on a Linux server. */
export const installCommand = (address: string, token: string) => `curl -fsS ${address}/install.sh | sudo sh -s -- --token ${token}`

/** The same for a small system without curl, such as Debian as it is installed. */
export const wgetCommand = (address: string, token: string) => `wget -qO- ${address}/install.sh | sudo sh -s -- --token ${token}`

/** The same command for someone who is signed in as root. Proxmox VE and Debian
 * may not even have sudo. */
export const withoutSudo = (command: string) => command.replace(/\bsudo /g, '')

/** People sign in to Proxmox VE as root. Its web page is on port 8006. */
export const isProxmox = (host: { name: string; web_link: string | null; links: { url: string }[] }) =>
  /proxmox|\bpve/i.test(host.name) || [host.web_link, ...host.links.map((l) => l.url)].some((url) => /^https?:\/\/[^/]+:8006(\/|$)/.test(url ?? ''))

/** For a Windows server, in a PowerShell that an administrator opened. Server
 * 2016 speaks TLS 1.2 only when it is told to. */
export const windowsCommand = (address: string, token: string) =>
  `[Net.ServicePointManager]::SecurityProtocol = 'Tls12'; & ([scriptblock]::Create((irm ${address}/install.ps1))) -Token ${token}`

/** Takes the agent off a Linux server. The package differs, and a system that
 * we do not know got none. */
export function uninstallCommand(osName: string): string {
  if (/debian|ubuntu|proxmox|mint|raspbian|kali|pop!_os/i.test(osName)) return 'sudo apt purge sentinel-agent'
  if (/suse/i.test(osName)) return 'sudo zypper remove sentinel-agent'
  if (/red hat|alma|rocky|centos|fedora|oracle|amazon/i.test(osName)) return 'sudo dnf remove sentinel-agent'
  return "sudo sh -c 'systemctl disable --now sentinel-agent-update.path sentinel-agent-packages.timer sentinel-agent-disks.timer sentinel-agent; rm -rf /usr/bin/sentinel-agent /usr/libexec/sentinel-agent /etc/systemd/system/sentinel-agent.service /etc/systemd/system/sentinel-agent-*.* /var/lib/sentinel-agent /var/lib/sentinel-agent-packages /var/lib/sentinel-agent-disks /etc/sentinel-agent'"
}

/** The agent speaks nothing else, but to the machine it runs on. */
export const reachable = (address: string) => /^(https:\/\/|http:\/\/(127\.0\.0\.1|localhost)(:|$))/.test(address)

export type AgentLook = 'reports' | 'silent' | 'renew' | 'revoked' | 'waiting'

export const lookOf = (a: Pick<Agent, 'state' | 'silent'>): AgentLook => (a.state === 'trusted' ? (a.silent ? 'silent' : 'reports') : a.state)

/** `short`: its label. `long`: what it means, and what to do. */
interface Reason {
  short: string
  long: string
}

const REASONS: Record<string, Reason> = {
  no_token: { short: 'No install token', long: 'It was installed without a token.' },
  unknown_token: { short: 'Token not known', long: 'Its token is not one of this Sentinel, or was deleted long ago.' },
  revoked_token: { short: 'Token taken back', long: 'Its token was taken back, or the account that made it is disabled.' },
  used_token: { short: 'Token used up', long: 'Its token was already used for another server.' },
  expired_token: { short: 'Token expired', long: 'Its token was used after its time.' },
  wrong_address: { short: 'Other network', long: 'Its token may not be used from this address.' },
  same_name: { short: 'Same name', long: 'A host with this name exists. Is it the same server?' },
  same_address: { short: 'Same address', long: 'A host with this address exists. Is it the same server?' },
  host_has_agent: { short: 'Host has an agent', long: 'That host has an agent that still reports. Was the server installed again?' },
  several_hosts: { short: 'Fits several hosts', long: 'More than one host fits this server.' },
  other_host: { short: 'Another host', long: 'Its token was made for another host.' },
  no_name: { short: 'No name', long: 'The server does not say its name.' },
  clone: { short: 'Copied machine', long: 'Two servers use one key, so one is a copy of the other. Approve each one.' },
  copy: { short: 'Copy of a server', long: 'It was copied from another server, with the agent in it. The original goes on as before.' },
  asked: { short: 'New key asked for', long: 'Someone asked it for a new key.' },
  by_person: { short: 'Removed', long: 'Someone removed it here, or rejected it.' },
  replaced: { short: 'Replaced', long: 'The host has a newer agent.' },
}

/** What this page does not know yet is shown as it is. */
export const reasonOf = (reason: string): Reason => REASONS[reason] ?? { short: reason.replaceAll('_', ' ') || 'Waiting', long: '' }

/** The host that an agent which waits may well be: a question with two answers. */
export const looksLike = (a: Pick<Agent, 'state' | 'reason' | 'may_be'>) => (a.state === 'waiting' && ['same_name', 'same_address', 'host_has_agent'].includes(a.reason) ? a.may_be?.host : undefined)

export function matches(a: Agent, text: string): boolean {
  const find = text.trim().toLowerCase()
  return [a.host?.name, a.hostname, a.own_address, a.address, a.os_name, a.version].some((x) => x?.toLowerCase().includes(find))
}

/** Where a server is, for people who have to know it: its own address, and the
 * one it connects from when that is another. */
export const placeOf = (a: Pick<Agent, 'address' | 'own_address'>): string =>
  a.own_address && a.address && a.own_address !== a.address ? `${a.own_address}, connects from ${a.address}` : (a.own_address ?? a.address ?? '')

/** By the name that the list shows. */
export const byName = (a: Agent, b: Agent) => (a.host?.name ?? a.hostname).localeCompare(b.host?.name ?? b.hostname, 'en-US', { numeric: true })
