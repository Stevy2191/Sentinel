import { useState } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { bytes } from '../system/health'
import { bits, formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { Switch } from '../ui'
import { MonitorNote } from './MonitorNote'
import { useMonitor, type Changed } from './monitor'
import { checkOf, containersOf, failedText, isBad, openText, portsOf, portText, runningText, servicesOf, upFor, type Container, type OpenPort, type Server, type SystemService } from './server'
import { StatesCard, type StateColumn } from './StatesCard'

const TITLES = { linux: 'Linux services', windows: 'Windows services', unknown: 'Services of the system' }

/** What runs on the server: the containers of Docker, and the services of its
 * system. Not to be confused with what Sentinel checks. */
export function SystemTab({ host, server, services }: { host: number; server: Server; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host)
  const mayEdit = can(useMe(), 'inventory.edit')
  const monitor = useMonitor(host)
  const [changed, setChanged] = useState<Changed | null>(null)
  const [touched, setTouched] = useState<ReadonlySet<string>>(new Set())
  const set = (s: SystemService, on: boolean) =>
    monitor.mutate(
      { name: s.name, on },
      {
        onSuccess: () => {
          setTouched(new Set([...touched, s.name]))
          setChanged(on ? null : { name: s.name, warned: isBad(s), others: [] })
        },
      },
    )
  const check = (metric: string) => (name: string) => checkOf(metric, name, offers, services ?? [])
  if (values.isPending) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  const containers = containersOf(values.data ?? [])
  const system = servicesOf(values.data ?? [], offers).map((s) => ({ ...s, stays: touched.has(s.name) }))
  const ports = portsOf(values.data ?? [], containers)
  if (containers.length + system.length + ports.length === 0) return <EmptyState title="Nothing read yet">The services show a minute after the agent&rsquo;s first report.</EmptyState>
  // Without the check of all services there is nothing to leave one out of.
  const watched = offers.some((o) => o.kind === 'agent' && o.metric === 'services_trouble' && o.service_id !== null)
  const own = check('service_state')
  const switches: Array<StateColumn<SystemService>> = [
    {
      name: 'Monitor',
      value: (s) => (s.off ? 0 : 1),
      render: (s) => {
        const itself = own(s.name)
        if (itself)
          return (
            <Link to={`/services/${itself.id}`} className="text-brand hover:underline" aria-label={`The check of ${s.name}`}>
              Own check
            </Link>
          )
        return mayEdit ? <Switch label={`Monitor ${s.name}`} on={!s.off} disabled={monitor.isPending} onChange={(on) => set(s, on)} /> : <span className={s.off ? 'text-muted' : ''}>{s.off ? 'Off' : 'On'}</span>
      },
    },
  ]
  return (
    <div className="grid gap-4">
      <StatesCard title="Docker containers" detail={runningText(containers)} one="Container" found={containers} check={check('container_state')} more={COLUMNS} />
      <StatesCard title={TITLES[server.os]} detail={failedText(system)} one="Service" found={system} check={own} more={watched ? switches : []} note={changed && <MonitorNote key={changed.name} host={host} changed={changed} onChange={setChanged} />} />
      <StatesCard title="Open ports" detail={openText(ports)} one="Port" found={ports} check={check('listening_port')} more={PROGRAM} />
    </div>
  )
}

const NONE = <span className="text-muted">—</span>
const HEALTH: Record<string, [string, string]> = { healthy: ['✓', 'text-ok'], unhealthy: ['✕', 'text-crit'], starting: ['…', 'text-muted'] }
/** The worst first. */
const HEALTHS = ['unhealthy', 'starting', 'healthy']

const number = (name: string, value: (c: Container) => number | null, text: (n: number) => string): StateColumn<Container> => ({
  name,
  value,
  right: true,
  render: (c) => {
    const n = value(c)
    return n === null ? NONE : text(n)
  },
})
const both = (name: string, value: (c: Container) => [number, number] | null, text: (n: number) => string): StateColumn<Container> => ({
  name,
  off: true,
  right: true,
  value: (c) => value(c)?.reduce((a, b) => a + b) ?? null,
  render: (c) => value(c)?.map((n) => (n === 0 ? '0' : text(n))).join(' / ') ?? NONE,
})
const lines = (name: string, value: (c: Container) => string[], off?: boolean): StateColumn<Container> => ({
  name,
  off,
  look: 'whitespace-nowrap font-mono text-xs',
  value: (c) => value(c)[0] ?? null,
  render: (c) =>
    value(c).length === 0
      ? NONE
      : value(c).map((line) => (
          <span key={line} className="block">
            {line}
          </span>
        )),
})

const PROGRAM: Array<StateColumn<OpenPort>> = [{ name: 'Program', look: 'break-words font-mono text-xs', value: (p) => p.program || null, render: (p) => p.program || NONE }]

const COLUMNS: Array<StateColumn<Container>> = [
  {
    name: 'Health',
    look: 'whitespace-nowrap',
    value: (c) => (c.health ? HEALTHS.indexOf(c.health) : null),
    render: (c) => {
      const [mark, color] = HEALTH[c.health ?? ''] ?? []
      if (!c.health) return NONE
      return (
        <span className={color}>
          <span aria-hidden>{mark} </span>
          {c.health.charAt(0).toUpperCase() + c.health.slice(1)}
        </span>
      )
    },
  },
  number('Up for', (c) => c.up, upFor),
  number('Restarts', (c) => c.restarts, (n) => n.toLocaleString('en-US')),
  number('CPU', (c) => c.cpu, (n) => formatValue(Math.round(n * 10) / 10, '%')),
  number('Memory', (c) => c.memory, bytes),
  { name: 'Image', look: 'min-w-40 break-all font-mono text-xs', value: (c) => c.image, render: (c) => c.image ?? NONE },
  lines('Ports', (c) => c.ports.map(portText)),
  both('Network in / out', (c) => c.network, bits),
  both('Disk read / written', (c) => c.disk, (n) => formatValue(n, 'B/s')),
  { ...number('Image age', (c) => c.imageAge, upFor), off: true },
  lines('IP address', (c) => c.addresses, true),
]
