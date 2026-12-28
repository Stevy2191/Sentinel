import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { bytes, count, uptime } from '../system/health'
import { Tile } from '../system/Tiles'
import { formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Card, cx } from '../ui'
import { checkOf, clockText, containersOf, fullIn, servicesOf, type Container, type Disk, type Server, type SystemService } from './server'

/** What the agent said last, by the name of the value. */
function useNow(host: number) {
  const values = useDeviceValues(host).data
  return (metric: string) => values?.find((v) => v.metric === metric && v.instance === '' && v.value !== null)
}

/** Over everything that the agent said, once it says nothing any more. */
function OldValues({ server }: { server: Server }) {
  return (
  <p className="rounded-xl border border-line bg-surface px-5 py-3 text-sm">
    <span aria-hidden className="text-warn">▲ </span>
    <strong className="font-semibold">These values are old.</strong> The agent reported last <Time at={server.last_seen_at} style="relative" />, and nothing below is newer than that.
  </p>
  )
}

/** A server at a glance: only what its agent says. */
export function ServerTiles({ host, server }: { host: number; server: Server }) {
  const now = useNow(host)
  const number = (metric: string) => now(metric)?.value ?? null
  const cpu = now('cpu_pct')
  const [memory, used, total, swap, load, people] = ['memory_pct', 'memory_used', 'memory_total', 'swap_pct', 'load_5', 'signed_in_users'].map(number)
  const up = now('uptime')
  const joined = (...parts: Array<string | false>) => parts.filter(Boolean).join(' · ')
  // While the agent is silent it is not known how long the server has been up.
  const since = up && !server.silent ? Math.max(0, Date.now() / 1000 - up.at) : 0
  return (
    <>
    {server.silent && <OldValues server={server} />}
    <dl className="grid grid-cols-2 gap-3 empty:hidden sm:grid-cols-4">
      {cpu?.value != null && (
        <Tile small name="CPU" value={formatValue(Math.round(cpu.value), '%')}>
          {joined(load != null && `load ${load.toFixed(1)}`, cpu.high !== null && `busiest minute in 24 h ${formatValue(Math.round(cpu.high), '%')}`)}
        </Tile>
      )}
      {memory != null && (
        <Tile small name="Memory" value={formatValue(Math.round(memory), '%')}>
          {joined(used != null && total != null && `${bytes(used)} of ${bytes(total)}`, swap != null && `swap ${Math.round(swap)}%`)}
        </Tile>
      )}
      {up?.value != null && (
        <Tile small name="Uptime" value={uptime(up.value + since)}>
          since <Time at={up.at - up.value} />
        </Tile>
      )}
      {people != null && (
        <Tile small name={server.silent ? 'Signed in' : 'Signed in now'} value={people === 0 ? 'Nobody' : count(people, 'user')}>
          {''}
        </Tile>
      )}
    </dl>
    </>
  )
}

const BAR = { OK: 'bg-brand', WARNING: 'bg-warn', CRITICAL: 'bg-crit' } as Record<string, string>
const TEXT = { WARNING: 'text-warn', CRITICAL: 'text-crit' } as Record<string, string>

/** How full each disk is, and when it is full. The color is that of its check. */
export function DisksCard({ host, disks, services }: { host: number; disks: Disk[]; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  if (disks.length === 0) return null
  return (
    <Card tight title="Disks">
      <div className="overflow-x-auto">
        <table className="w-full text-sm" aria-label="Disks">
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className="py-1.5 pr-4 font-medium">Disk</th>
              <th className="w-2/5 py-1.5 pr-4 font-medium">Used</th>
              <th className="py-1.5 pr-4 font-medium">Space</th>
              <th className="py-1.5 font-medium">Full in</th>
            </tr>
          </thead>
          <tbody>
            {disks.map((d) => {
              const check = checkOf('storage_pct', d.name, offers, services ?? [])
              const state = check?.state ?? ''
              return (
                <tr key={d.name} className="border-b border-line/60 last:border-0">
                  <th scope="row" className="break-all py-2 pr-4 text-left font-mono text-xs font-normal">
                    {check ? (
                      <Link to={`/services/${check.id}`} className="text-brand hover:underline">
                        {d.name}
                      </Link>
                    ) : (
                      d.name
                    )}
                  </th>
                  <td className="py-2 pr-4">
                    <div className="flex items-center gap-3">
                      <div aria-hidden className="h-2 min-w-12 flex-1 overflow-hidden rounded-full bg-raised">
                        <div className={cx('h-full rounded-full', BAR[state] ?? 'bg-brand')} style={{ width: `${Math.min(100, d.percent)}%` }} />
                      </div>
                      <span className={cx('w-12 text-right tabular-nums', TEXT[state])}>
                        {TEXT[state] && <span aria-hidden>▲ </span>}
                        {Math.round(d.percent)}%
                      </span>
                    </div>
                  </td>
                  <td className="whitespace-nowrap py-2 pr-4 text-muted">{d.used_bytes !== null && d.total_bytes !== null ? `${bytes(d.used_bytes)} of ${bytes(d.total_bytes)}` : '—'}</td>
                  <td className={cx('py-2', d.full_in_days !== null && d.full_in_days < 7 ? 'text-warn' : d.full_in_days === null && 'text-muted')}>{fullIn(d)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}

/** How many are shown before someone asks for all. */
const FEW = 5
const LOOKS = { failed: ['✕ ', 'text-crit'], stopped: ['✕ ', 'text-crit'], unhealthy: ['✕ ', 'text-crit'], restarting: ['▲ ', 'text-warn'], running: ['✓ ', 'text-ok'] } as Record<string, [string, string]>

interface ListProps<T> {
  title: string
  /** What one is called, over the names. */
  one: string
  found: T[]
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
  /** More columns, all numbers. */
  more?: Array<[string, (it: T) => string]>
}

/** What runs on a server, with its state: those in trouble first. */
function StatesCard<T extends SystemService>({ title, one, found, check, more = [] }: ListProps<T>) {
  const [all, setAll] = useState(false)
  if (found.length === 0) return null
  return (
    <Card
      tight
      title={title}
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
              <th className="w-2/5 py-1.5 pr-4 font-medium">Now</th>
              <th className="py-1.5 font-medium">{one}</th>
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
                  <td className="py-2 pr-4">
                    <span className={color}>
                      <span aria-hidden>{mark}</span>
                      {s.state.charAt(0).toUpperCase() + s.state.slice(1)}
                    </span>
                    {s.more && <span className="text-muted">, {s.more}</span>}
                  </td>
                  <th scope="row" className="break-all py-2 text-left font-mono text-xs font-normal">
                    {watched ? (
                      <Link to={`/services/${watched.id}`} className="text-brand hover:underline">
                        {s.name}
                      </Link>
                    ) : (
                      s.name
                    )}
                  </th>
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

/** The services of its system, and the containers of Docker. */
export function RunningCards({ host, services }: { host: number; services: ServiceStatus[] | undefined }) {
  const offers = useOffers(host).data?.offers ?? []
  const values = useDeviceValues(host).data ?? []
  const check = (metric: 'service_state' | 'container_state') => (name: string) => checkOf(metric, name, offers, services ?? [])
  return (
    <>
      <StatesCard title="Services of the system" one="Service" found={servicesOf(values)} check={check('service_state')} />
      <StatesCard title="Containers" one="Container" found={containersOf(values)} check={check('container_state')} more={USE} />
    </>
  )
}

const USE: Array<[string, (c: Container) => string]> = [
  ['CPU', (c) => (c.cpu === null ? '—' : formatValue(Math.round(c.cpu * 10) / 10, '%'))],
  ['Memory', (c) => (c.memory === null ? '—' : bytes(c.memory))],
  ['Restarts', (c) => c.restarts?.toLocaleString('en-US') ?? '—'],
]

/** How the agent itself is doing. */
export function AgentCard({ host, server }: { host: number; server: Server }) {
  const now = useNow(host)
  const [cpu, memory, waiting, clock] = ['agent_cpu', 'agent_memory', 'agent_waiting', 'clock_difference'].map((m) => now(m)?.value ?? null)
  const rows: Array<[string, ReactNode]> = [
    [
      'Last report',
      <span key="seen" className={cx(server.silent && 'text-crit')}>
        {server.silent && '✕ Silent, '}
        <Time at={server.last_seen_at} style="relative" />
      </span>,
    ],
    ['Version', server.version],
    ['Its own use', cpu != null && memory != null && !server.silent ? `${formatValue(cpu, '%')} CPU, ${bytes(memory)} memory` : null],
    ['Reports waiting', waiting ? waiting.toLocaleString('en-US') : null],
    ['Clock', clock != null && !server.silent ? clockText(clock) : null],
  ]
  return (
    <Card
      tight
      title="Agent"
      actions={
        <Link to="/hosts/agents" className="text-brand hover:underline">
          All agents
        </Link>
      }
    >
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="break-words">{v}</dd>
            </div>
          ))}
      </dl>
    </Card>
  )
}
