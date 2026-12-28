import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { bytes } from '../system/health'
import { formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { checkOf, containersOf, failedText, runningText, servicesOf, type Container, type Server } from './server'
import { StatesCard, type NumberColumn } from './StatesCard'

const TITLES = { linux: 'Linux services', windows: 'Windows services', unknown: 'Services of the system' }

/** What runs on the server: the containers of Docker, and the services of its
 * system. Not to be confused with what Sentinel checks. */
export function SystemTab({ host, server, services }: { host: number; server: Server; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host)
  const check = (metric: string) => (name: string) => checkOf(metric, name, offers, services ?? [])
  if (values.isPending) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  const [containers, system] = [containersOf(values.data ?? []), servicesOf(values.data ?? [])]
  if (containers.length + system.length === 0) return <EmptyState title="Nothing read yet">The services show a minute after the agent&rsquo;s first report.</EmptyState>
  return (
    <div className="grid gap-4">
      <StatesCard title="Docker containers" detail={runningText(containers)} one="Container" found={containers} check={check('container_state')} more={USE} />
      <StatesCard title={TITLES[server.os]} detail={failedText(system)} one="Service" found={system} check={check('service_state')} />
    </div>
  )
}

const USE: Array<NumberColumn<Container>> = [
  { name: 'CPU', value: (c) => c.cpu, text: (n) => formatValue(Math.round(n * 10) / 10, '%') },
  { name: 'Memory', value: (c) => c.memory, text: bytes },
  { name: 'Restarts', value: (c) => c.restarts, text: (n) => n.toLocaleString('en-US') },
]
