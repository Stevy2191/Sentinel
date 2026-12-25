import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import type { Detected } from '../devices/devices'
import { Time } from '../time/Time'
import { Button, buttonClass, useToast } from '../ui'
import { copyText } from '../ui/copy'
import type { Service } from '../service/service'
import { LIVE } from '../live/live'
import { useMapOf } from '../map/map'
import type { ServiceStatus } from '../status/types'
import { rdpFile, reachBy, sshLink, type Host } from './host'
import { actionsOf, isDevice, siteUrl } from './host-kinds'

interface Ping {
  address: string
  sent: number
  received: number
  loss_pct: number
  min_ms: number | null
  avg_ms: number | null
  max_ms: number | null
}

interface Trace {
  address: string
  reached: boolean
  hops: Array<{ number: number; address: string | null; times_ms: number[] }>
}

interface Result {
  title: string
  at: number
  lines: string[]
  /** The one of Network tools that says more. */
  tool?: 'ping' | 'mtr'
}

const ms = (v: number | null | undefined) => (v === null || v === undefined ? '?' : v < 10 ? v.toFixed(1) : String(Math.round(v)))
const wide = (text: string, width: number) => text.padEnd(width)

const pingLines = (p: Ping) => [
  `${p.sent} sent, ${p.received} received, ${Math.round(p.loss_pct)}% loss`,
  ...(p.received > 0 ? [`round trip min/avg/max ${ms(p.min_ms)}/${ms(p.avg_ms)}/${ms(p.max_ms)} ms`] : ['Nothing came back. A firewall may drop pings even when the host is up.']),
]

const traceLines = (t: Trace) => [
  ...t.hops.map((h) => `${String(h.number).padStart(2)}  ${wide(h.address ?? '*', 16)} ${h.times_ms.map((v) => `${ms(v)} ms`).join('  ')}`.trimEnd()),
  ...(t.reached ? [] : [`${t.address} did not answer. Firewalls often drop these packets, so the path may go on.`]),
]

const snmpLines = (d: Detected) => [
  d.message + (d.credential ? ` It accepts ${d.credential.name}.` : ''),
  ...d.tried.map((t) => `${t.name}: ${t.error}`),
  ...(d.description ? [d.description] : []),
]

/** Run something against the host now, and see what came of it. Only what
 * fits the host is offered. `onMap`: this is on the network map already. */
export function QuickActions({ host, services, onMap }: { host: Host; services: ServiceStatus[] | undefined; onMap?: boolean }) {
  const me = useMe()
  const toast = useToast()
  const [result, setResult] = useState<Result | null>(null)
  const run = useMutation({
    mutationFn: async (what: 'check' | 'ping' | 'traceroute' | 'snmp'): Promise<Result> => {
      const at = Date.now() / 1000
      if (what === 'check') {
        const { queued } = await api<{ queued: number }>('POST', `/hosts/${host.id}/check-now`)
        return { title: 'Check now', at, lines: [queued === 1 ? '1 check is running. Its result shows on this page.' : `${queued} checks are running. Their results show on this page.`] }
      }
      if (what === 'ping') {
        const p = await api<Ping>('POST', `/hosts/${host.id}/tools/ping`)
        return { title: `Ping ${p.address}`, at, lines: pingLines(p), tool: 'ping' }
      }
      if (what === 'snmp') {
        const d = await api<Detected>('POST', '/devices/detect', { address: target, folder_id: host.folder_id })
        return { title: `SNMP test of ${d.address}`, at, lines: snmpLines(d) }
      }
      const t = await api<Trace>('POST', `/hosts/${host.id}/tools/traceroute`)
      return { title: `Traceroute to ${t.address}`, at, lines: traceLines(t), tool: 'mtr' }
    },
    onMutate: () => setResult(null),
    onSuccess: setResult,
  })
  const target = reachBy(host)
  // Sentinel reports on itself every minute: nothing to run.
  const itself = host.check_mode === 'self'
  const busy = (what: string) => run.isPending && run.variables === what
  const off = run.isPending || !target
  const command = `ssh ${target}`
  const fits = actionsOf(host, services)
  const check = fits.includes('check') && can(me, 'problems.act') && !itself
  const tools = fits.includes('ping') && can(me, 'tools.use') && (!!target || !itself)
  const site = fits.includes('site')
  const snmp = !!target && !!services?.some((s) => s.kind === 'snmp') && can(me, 'inventory.edit')
  const remote = fits.includes('ssh') && target
  const desktop = fits.includes('desktop') && target
  const mapOf = useMapOf(host.id, !onMap && isDevice(host.kind)).data
  const map = !onMap && mapOf
  if (!map && !check && !tools && !snmp && !site && !remote) return null
  return (
    <section aria-label="Quick actions">
      <div className="flex flex-wrap gap-2">
        {check && (
          <Button size="sm" variant="primary" busy={busy('check')} disabled={run.isPending} onClick={() => run.mutate('check')}>
            Check now
          </Button>
        )}
        {site && <OpenSite host={host} />}
        {tools && (
          <>
            <Button size="sm" busy={busy('ping')} disabled={off} onClick={() => run.mutate('ping')}>
              Ping
            </Button>
            <Button size="sm" busy={busy('traceroute')} disabled={off} onClick={() => run.mutate('traceroute')}>
              Traceroute
            </Button>
          </>
        )}
        {snmp && (
          <Button size="sm" busy={busy('snmp')} disabled={off} onClick={() => run.mutate('snmp')}>
            SNMP test
          </Button>
        )}
        {remote && (
          <>
            <Button
              size="sm"
              onClick={() =>
                void copyText(command).then((done) =>
                  toast.push(done ? { kind: 'success', title: 'Copied', detail: command } : { kind: 'info', title: 'Type this in a terminal', detail: command }),
                )
              }
            >
              Copy SSH command
            </Button>
            <a href={sshLink(remote)} className={buttonClass('secondary', 'sm')} title="Opens the SSH app of your computer, if it has one">
              Open SSH
            </a>
          </>
        )}
        {map && (
          <Link to={`/map?folder=${map}&host=${host.id}`} className={buttonClass('secondary', 'sm')}>
            Show on map
          </Link>
        )}
        {desktop && (
          <a href={`data:application/x-rdp;charset=utf-8,${encodeURIComponent(rdpFile(desktop))}`} download={`${host.name}.rdp`} className={buttonClass('secondary', 'sm')}>
            Remote Desktop file
          </a>
        )}
      </div>
      <div aria-live="polite">
        {run.isPending && <p className="mt-3 text-sm text-muted">{run.variables === 'traceroute' ? 'Following the path. This can take ten seconds.' : 'Working…'}</p>}
        {run.isError && <p className="mt-3 rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">{run.error.message}</p>}
        {result && (
          <div className="mt-3 rounded-md border border-line bg-surface px-4 py-3">
            <p className="flex items-baseline justify-between gap-3 text-sm">
              <strong className="font-semibold">{result.title}</strong>
              <span className="text-xs text-muted">
                {result.tool && (
                  <Link to={`/tools/network?${new URLSearchParams({ tool: result.tool, target: host.name })}`} className="mr-3 text-brand hover:underline">
                    Open in Network tools
                  </Link>
                )}
                <Time at={result.at} style="clock" />
              </span>
            </p>
            <pre className="mt-1 overflow-x-auto whitespace-pre-wrap font-mono text-xs">{result.lines.join('\n')}</pre>
          </div>
        )}
      </div>
    </section>
  )
}

function OpenSite({ host }: { host: Host }) {
  const services = useQuery({ queryKey: ['host', host.id, 'services'], queryFn: ({ signal }) => api<Service[]>('GET', `/hosts/${host.id}/services`, undefined, signal), meta: LIVE })
  const url = services.data && siteUrl(host, services.data)
  if (!url) return null
  return (
    <a href={url} target="_blank" rel="noopener noreferrer" className={buttonClass('secondary', 'sm')}>
      Open website <span aria-hidden>↗</span>
    </a>
  )
}
