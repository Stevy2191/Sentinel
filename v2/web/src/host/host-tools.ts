import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import type { Detected } from '../devices/devices'
import { useMapOf } from '../map/map'
import type { ServiceStatus } from '../status/types'
import { useToast } from '../ui'
import { copyText } from '../ui/copy'
import { reachBy, type Host } from './host'
import { actionsOf, isDevice } from './host-kinds'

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

export interface Result {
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

/** What can be run against a host now, and what came of it. Only what fits the
 * host is offered. `onMap`: this is on the network map already. */
export function useHostTools(host: Host, services: ServiceStatus[] | undefined, onMap = false) {
  const me = useMe()
  const toast = useToast()
  const [result, setResult] = useState<Result | null>(null)
  const target = reachBy(host)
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
  // Sentinel reports on itself every minute: nothing to run.
  const itself = host.check_mode === 'self'
  const fits = actionsOf(host, services)
  const command = `ssh ${target}`
  const mapOf = useMapOf(host.id, !onMap && isDevice(host.kind)).data
  return {
    run,
    result,
    target,
    check: fits.includes('check') && can(me, 'problems.act') && !itself,
    /** Ping and traceroute. */
    trace: fits.includes('ping') && can(me, 'tools.use') && (!!target || !itself),
    snmp: !!target && !!services?.some((s) => s.kind === 'snmp') && can(me, 'inventory.edit'),
    site: fits.includes('site'),
    ssh: fits.includes('ssh') ? target : null,
    desktop: fits.includes('desktop') ? target : null,
    /** The map it is on. */
    map: (!onMap && mapOf) || null,
    copySsh: () =>
      void copyText(command).then((done) =>
        toast.push(done ? { kind: 'success', title: 'Copied', detail: command } : { kind: 'info', title: 'Type this in a terminal', detail: command }),
      ),
  }
}

export type HostToolset = ReturnType<typeof useHostTools>
