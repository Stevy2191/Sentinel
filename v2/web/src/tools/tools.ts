import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useMeetDevice } from '../own-credentials/meet-device'

export type Tool = 'ping' | 'mtr' | 'traceroute' | 'dns' | 'ports' | 'certificate'

/** As the server keeps them; what a tool does not use is left out. */
export interface Options {
  count?: number
  every_ms?: number
  size?: number
  with?: 'icmp' | 'udp'
  record?: string
  server?: string
  ports?: string
  port?: number
}

/** A device to ask from, instead of the Sentinel server. */
export interface From {
  host: number
  address?: string
  /** One of your own credentials, instead of the shared ones. */
  own_credential?: number
}

/** A device that can ping and trace, with the addresses it has itself. */
export interface Place {
  host: { id: number; name: string }
  addresses: Array<{ address: string; port: string; description: string }>
  /** A shared credential is meant for it. */
  shared: boolean
}

/** Most pings from a device; the server says so, too. */
export const MOST_FROM_DEVICE = 30

export const fromDevice = (tool: Tool) => tool === 'ping' || tool === 'traceroute'

/** "Vlan50, Phones: 10.20.50.1". */
export const placeName = (a: Place['addresses'][number]) => `${[a.port, a.description].filter(Boolean).join(', ')}: ${a.address}`

export interface Run {
  id: number
  tool: Tool
  status: 'running' | 'done' | 'stopped' | 'failed' | 'interrupted'
  by: string
  mine: boolean
  /** The device it ran on; null for the Sentinel server. */
  from: { host_id: number | null; name: string; address: string | null; own: boolean } | null
  target: string
  address: string | null
  host: { id: number; name: string } | null
  options: Options
  summary: string
  error: string | null
  started_at: number
  finished_at: number | null
}

export interface PathStep {
  number: number
  addresses: string[]
  times_ms: Array<number | null>
}

export interface Certificate {
  name: string
  problem: string | null
  protocol: string
  ms: number
  subject: string
  issuer: string
  names: string[]
  not_before: number
  not_after: number
  key: string
  signature: string
  weak: string[]
  sent: number
}

export interface PortFound {
  port: number
  state: 'open' | 'closed' | 'silent'
  ms: number | null
}

export type Found =
  | { kind: 'ping'; asked: number; answers: Array<{ n: number; ms: number | null }>; said?: string }
  | { kind: 'path'; reached: boolean; rounds: number; asked: number; steps: PathStep[]; names: Record<string, string>; said?: string }
  | { kind: 'dns'; name: string; answers: string[]; ms: number | null }
  | { kind: 'ports'; asked: number; ports: PortFound[] }
  | { kind: 'certificate'; certificate: Certificate | null }

export interface RunDetails {
  run: Run
  found: Found | null
  hosts: Record<string, { id: number; name: string }>
}

export interface Maker {
  asked: string
  mac: string | null
  maker: string | null
  made_up: boolean
  group: boolean
}

export const TOOL_NAMES: Record<Tool, string> = {
  ping: 'Ping',
  mtr: 'MTR',
  traceroute: 'Traceroute',
  dns: 'DNS lookup',
  ports: 'Port check',
  certificate: 'Certificate',
}

export const RECORDS = ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS', 'SOA', 'PTR', 'SRV']

export const useRun = (id: number | null) =>
  useQuery({
    enabled: id !== null,
    queryKey: ['tools', 'run', id],
    queryFn: ({ signal }) => api<RunDetails>('GET', `/tools/runs/${id}`, undefined, signal),
    refetchInterval: (q) => (q.state.data?.run.status === 'running' ? 700 : false),
    // What is over does not change.
    staleTime: (q) => (q.state.data && q.state.data.run.status !== 'running' ? Infinity : 0),
  })

export function useRuns(tool: Tool | '', q: string, before: number | null) {
  const query = new URLSearchParams({ ...(tool && { tool }), ...(q && { q }), ...(before !== null && { before: String(before) }) })
  return useQuery({ queryKey: ['tools', 'runs', query.toString()], queryFn: ({ signal }) => api<{ items: Run[]; more: boolean }>('GET', `/tools/runs?${query}`, undefined, signal), placeholderData: keepPreviousData })
}

/** "core-sw-01 (10.20.50.1)", or the Sentinel server. */
export const ranFrom = ({ from }: Run) => (from ? `${from.name}${from.address ? ` (${from.address})` : ''}` : 'the Sentinel server')

/** The devices from which a tool can run. */
export const usePlaces = (tool: Tool) => useQuery({ enabled: fromDevice(tool), queryKey: ['tools', 'places'], queryFn: ({ signal }) => api<Place[]>('GET', '/tools/places', undefined, signal), staleTime: 60_000 })

export function useStart() {
  const meet = useMeetDevice()
  return useMutation({ mutationFn: ({ from, ...ask }: { tool: Tool; target: string; options: Options; from?: From }) => meet((device_key) => api<{ id: number }>('POST', '/tools/runs', { ...ask, ...(from && { from: { ...from, device_key } }) })) })
}

export function useStop() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: number) => api<void>('POST', `/tools/runs/${id}/stop`),
    onSuccess: (_, id) => client.invalidateQueries({ queryKey: ['tools', 'run', id] }),
  })
}

export const useMakers = (q: string) => useQuery({ enabled: q !== '', queryKey: ['tools', 'makers', q], queryFn: ({ signal }) => api<Maker[]>('GET', `/tools/makers?q=${encodeURIComponent(q)}`, undefined, signal), staleTime: Infinity })

/** "1.2 ms", "35 ms". */
export const ms = (v: number | null | undefined) => (v === null || v === undefined ? '—' : v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`)

export interface Stats {
  sent: number
  back: number
  /** Percent. */
  loss: number
  last: number | null
  best: number | null
  average: number | null
  worst: number | null
  /** How much one answer differs from the next, on average. */
  jitter: number | null
}

/** In the order they were sent; null for those that did not come back. */
export function statsOf(times: Array<number | null>): Stats {
  const back = times.filter((t) => t !== null)
  const steps = back.slice(1).map((t, i) => Math.abs(t - (back[i] ?? t)))
  const mean = (all: number[]) => (all.length ? all.reduce((a, b) => a + b, 0) / all.length : null)
  return {
    sent: times.length,
    back: back.length,
    loss: times.length ? (100 * (times.length - back.length)) / times.length : 0,
    last: times.at(-1) ?? null,
    best: back.length ? Math.min(...back) : null,
    average: mean(back),
    worst: back.length ? Math.max(...back) : null,
    jitter: mean(steps),
  }
}

/** Loss that goes on to the end is real. A router that only answers some of
 * the packets meant for itself passes on the others, so what is lost after it
 * is much less. Half as much still counts: few packets vary by chance. */
export function realLoss(steps: PathStep[], i: number): boolean {
  const [here = 0, ...later] = steps.slice(i).map((s) => statsOf(s.times_ms).loss)
  return here > 0 && later.every((loss) => loss >= here / 2)
}

const SERVICES: Record<number, string> = {
  21: 'FTP', 22: 'SSH', 23: 'Telnet', 25: 'Mail (SMTP)', 53: 'DNS', 80: 'HTTP', 88: 'Kerberos', 110: 'Mail (POP3)', 111: 'RPC', 135: 'Windows RPC', 139: 'NetBIOS', 143: 'Mail (IMAP)', 179: 'BGP', 389: 'LDAP', 443: 'HTTPS', 445: 'Windows file sharing', 465: 'Mail (SMTPS)', 515: 'Printer (LPD)', 554: 'Video (RTSP)', 587: 'Mail (SMTP)', 631: 'Printer (IPP)', 636: 'LDAPS', 873: 'rsync', 902: 'VMware', 993: 'Mail (IMAPS)', 995: 'Mail (POP3S)', 1433: 'SQL Server', 1521: 'Oracle', 1723: 'PPTP', 2049: 'NFS', 3128: 'Proxy', 3306: 'MySQL', 3389: 'Remote Desktop', 5060: 'SIP', 5061: 'SIP (TLS)', 5432: 'PostgreSQL', 5900: 'VNC', 5985: 'WinRM', 5986: 'WinRM (TLS)', 6379: 'Redis', 8006: 'Proxmox', 8080: 'HTTP', 8443: 'HTTPS', 9100: 'Printer (raw)', 9200: 'Elasticsearch', 9443: 'HTTPS', 10050: 'Zabbix agent', 27017: 'MongoDB',
}

/** What usually listens there. */
export const serviceOn = (port: number) => SERVICES[port] ?? ''

/** Whole days from `now` (Unix seconds); below 0 once it is over. */
export const daysLeft = (until: number, now: number) => Math.floor((until - now) / 86_400)

const pad = (all: string[][]) => {
  const wide = all.reduce<number[]>((w, r) => r.map((c, i) => Math.max(w[i] ?? 0, c.length)), [])
  return all.map((r) => r.map((c, i) => c.padEnd(wide[i] ?? 0)).join('  ').trimEnd())
}

/** What a device was told and answered, word for word; '' for the server. */
export const saidIn = (found: Found | null) => (found && 'said' in found && found.said) || ''

/** Nothing that numbers or a table could show. */
export const isEmpty = (found: Found) => (found.kind === 'ping' && found.answers.length === 0) || (found.kind === 'path' && found.steps.length === 0)

/** The result as text, for a ticket or a chat. */
export function asText({ run, found }: RunDetails): string {
  const head = `${TOOL_NAMES[run.tool]} ${run.target}${run.address && run.address !== run.target ? ` (${run.address})` : ''}${run.from ? ` from ${ranFrom(run)}` : ''}, ${new Date(run.started_at * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC`
  const lines = (): string[] => {
    if (!found) return []
    // The device's own words say why.
    if (run.status === 'failed' && saidIn(found)) return ['', saidIn(found)]
    switch (found.kind) {
      case 'ping': {
        const s = statsOf(found.answers.map((a) => a.ms))
        return [`${s.sent} sent, ${s.back} answered, ${s.loss.toFixed(0)}% lost`, `best ${ms(s.best)}, average ${ms(s.average)}, worst ${ms(s.worst)}, jitter ${ms(s.jitter)}`]
      }
      case 'path':
        return pad([
          ['', 'Address', 'Name', 'Lost', 'Best', 'Average', 'Worst'],
          ...found.steps.map((step) => {
            const s = statsOf(step.times_ms)
            const [address = '*'] = step.addresses
            return [String(step.number), address, found.names[address] ?? '', `${s.loss.toFixed(0)}%`, ms(s.best), ms(s.average), ms(s.worst)]
          }),
        ])
      case 'dns':
        return found.answers
      case 'ports':
        return pad(found.ports.filter((p) => p.state === 'open').map((p) => [String(p.port), 'open', serviceOn(p.port)]))
      case 'certificate': {
        const c = found.certificate
        return c ? [c.problem ?? 'Trusted', `For ${c.subject}, from ${c.issuer}`, `Until ${new Date(c.not_after * 1000).toISOString().slice(0, 10)}`, `${c.protocol}, ${c.key}`] : []
      }
    }
  }
  return [head, ...(run.error ? [run.error] : []), ...lines()].join('\n')
}
