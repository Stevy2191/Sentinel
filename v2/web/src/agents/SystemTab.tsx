import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { bytes } from '../system/health'
import { bits, formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { checkOf, containersOf, failedText, openText, portsOf, portText, runningText, servicesOf, upFor, type Container, type OpenPort, type Server } from './server'
import { StatesCard, type StateColumn } from './StatesCard'

const TITLES = { linux: 'Linux services', windows: 'Windows services', unknown: 'Services of the system' }

/** What runs on the server: the containers of Docker, and the services of its
 * system. Not to be confused with what Sentinel checks. */
export function SystemTab({ host, server, services }: { host: number; server: Server; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host)
  const check = (metric: string) => (name: string) => checkOf(metric, name, offers, services ?? [])
  if (values.isPending) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  const [containers, system] = [containersOf(values.data ?? []), servicesOf(values.data ?? [])]
  const ports = portsOf(values.data ?? [], containers)
  if (containers.length + system.length + ports.length === 0) return <EmptyState title="Nothing read yet">The services show a minute after the agent&rsquo;s first report.</EmptyState>
  return (
    <div className="grid gap-4">
      <StatesCard title="Docker containers" detail={runningText(containers)} one="Container" found={containers} check={check('container_state')} more={COLUMNS} />
      <StatesCard title={TITLES[server.os]} detail={failedText(system)} one="Service" found={system} check={check('service_state')} />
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
