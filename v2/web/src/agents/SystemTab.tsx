import { useState } from 'react'
import { Link } from 'react-router'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { bytes } from '../system/health'
import { formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { Card } from '../ui'
import { checkOf, containersOf, failedText, runningText, servicesOf, type Container, type Server, type SystemService } from './server'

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

const USE: Array<[string, (c: Container) => string]> = [
  ['CPU', (c) => (c.cpu === null ? '—' : formatValue(Math.round(c.cpu * 10) / 10, '%'))],
  ['Memory', (c) => (c.memory === null ? '—' : bytes(c.memory))],
  ['Restarts', (c) => c.restarts?.toLocaleString('en-US') ?? '—'],
]

/** How many are shown before someone asks for all. */
const FEW = 10
const LOOKS = { failed: ['✕ ', 'text-crit'], stopped: ['✕ ', 'text-crit'], unhealthy: ['✕ ', 'text-crit'], restarting: ['▲ ', 'text-warn'], running: ['✓ ', 'text-ok'] } as Record<string, [string, string]>

interface ListProps<T> {
  title: string
  detail: string
  /** What one is called, over the names. */
  one: string
  found: T[]
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
  /** More columns, all numbers. */
  more?: Array<[string, (it: T) => string]>
}

/** What runs on a server, with its state: those in trouble first. */
function StatesCard<T extends SystemService>({ title, detail, one, found, check, more = [] }: ListProps<T>) {
  const [all, setAll] = useState(false)
  if (found.length === 0) return null
  return (
    <Card
      title={title}
      detail={detail}
      actions={
        found.length > FEW && (
          <button type="button" aria-expanded={all} className="text-brand hover:underline" onClick={() => setAll(!all)}>
            {all ? 'Show fewer' : `Show all ${found.length}`}
          </button>
        )
      }
    >
      <div className="overflow-x-auto">
        <table className="w-full text-sm" aria-label={title}>
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className="w-2/5 py-1.5 pr-4 font-medium">{one}</th>
              <th className="py-1.5 font-medium">Now</th>
              {more.map(([name]) => (
                <th key={name} className="py-1.5 pl-4 text-right font-medium">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {(all ? found : found.slice(0, FEW)).map((s) => {
              const watched = check(s.name)
              const [mark, color] = LOOKS[s.state] ?? ['', 'text-muted']
              return (
                <tr key={s.name} className="border-b border-line/60 last:border-0">
                  <th scope="row" className="break-all py-2 pr-4 text-left font-mono text-xs font-normal">
                    {watched ? (
                      <Link to={`/services/${watched.id}`} className="text-brand hover:underline">
                        {s.name}
                      </Link>
                    ) : (
                      s.name
                    )}
                  </th>
                  <td className="py-2">
                    <span className={color}>
                      <span aria-hidden>{mark}</span>
                      {s.state.charAt(0).toUpperCase() + s.state.slice(1)}
                    </span>
                    {s.more && <span className="text-muted">, {s.more}</span>}
                  </td>
                  {more.map(([name, text]) => (
                    <td key={name} className="whitespace-nowrap py-2 pl-4 text-right tabular-nums">
                      {text(s)}
                    </td>
                  ))}
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}
