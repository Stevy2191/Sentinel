import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { DiskTable } from '../agents/DiskTable'
import { checkOf, valueOf } from '../agents/server'
import { api } from '../api/client'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { useGraphData, type GraphValue } from '../graphs/graphs'
import { useWindow } from '../graphs/use-window'
import { DayGraph } from '../host/DayGraph'
import { GlanceTile } from '../host/GlanceTile'
import type { PastProblem } from '../host/host'
import { LatestEvents } from '../host/LatestEvents'
import { formatValue } from '../status/graph'
import { StateBadge } from '../status/StateBadge'
import type { ServiceStatus } from '../status/types'
import { bytes, uptime } from '../system/health'
import { Time } from '../time/Time'
import { Card } from '../ui'
import { Chip } from '../ui/Chip'
import { librariesOf, logUrl, nodesOf, partsOf, type HostMedia, type Part } from './media'
import { NowPlaying } from './NowPlaying'
import { LastWatched } from './WatchHistory'

interface MediaOverviewProps {
  host: number
  media: HostMedia
  services: ServiceStatus[] | undefined
  problems: PastProblem[] | undefined
  /** Whether they may see who watches what. */
  mayWatch: boolean
  onTab: (tab: string) => void
}

const GRAPHS = ['media_streams', 'media_bandwidth']

/** Everything a media server says of itself. What it does not report is left out. */
export function MediaOverview({ host, media, services = [], problems, mayWatch, onTab }: MediaOverviewProps) {
  const [from, to] = useWindow(24, null)
  const values = useDeviceValues(host).data ?? []
  const offers = useOffers(host).data?.offers ?? []
  const drawn = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) })
  const picked = GRAPHS.flatMap((m) => drawn.data?.find((v) => v.device && v.metric === m && v.instance === '') ?? [])
  const data = useGraphData(picked.map((v) => v.id), from, to)
  const graph = { data: data.data, error: drawn.error ?? data.error, loading: drawn.isPending || (picked.length > 0 && data.isPending), spans: data.data?.spans.filter((s) => s.kind === 'downtime'), upTo: null }
  const check = (metric: string, instance = '') => checkOf(metric, instance, offers, services, 'media')
  const answers = services.find((s) => s.id === media.service_id)
  const now = (metric: string) => valueOf(values, metric)
  const [streams, sent, average, cpu, memory, used, total, up] = ['media_streams', 'media_bandwidth', 'media_bandwidth_5m', 'media_cpu_pct', 'media_memory_pct', 'media_memory_used', 'media_memory_total', 'media_uptime'].map(now)
  const converted = now('media_converted')?.value
  const load = now('media_load_1')?.value
  const libraries = librariesOf(values)
  const high = (v: typeof sent) => v?.high != null && `24 h high ${formatValue(v.high, v.unit)}`
  const mine = services.filter((s) => s.kind === 'media')
  return (
    <div className="grid gap-4">
      {answers?.state === 'critical' && media.read_at !== null && (
        <p className="rounded-lg light-edge bg-surface px-5 py-3 text-sm">
          <span aria-hidden className="text-warn">▲ </span>
          <strong className="font-semibold">These values are old.</strong> {media.name} could be read last <Time at={media.read_at} style="relative" />, and nothing below is newer than that.
        </p>
      )}
      {media.read_at === null && <p className="rounded-lg light-edge bg-surface px-5 py-3 text-sm">{media.name} was not read yet. Its values show here in about a minute.</p>}
      <ul className="grid grid-cols-2 gap-3 empty:hidden lg:grid-cols-4 lg:gap-4" aria-label="At a glance">
        {streams?.value != null && (
          <GlanceTile name="Watching now" to="graphs" value={`${streams.value} ${streams.value === 1 ? 'stream' : 'streams'}`}>
            {[converted != null && `${converted} converted`, high(streams)].filter(Boolean).join(' · ')}
          </GlanceTile>
        )}
        {sent?.value != null && (
          <GlanceTile name="Sent in the last minute" to="graphs" value={formatValue(sent.value, sent.unit)}>
            {average?.value != null && <span className="whitespace-nowrap">5 min average {formatValue(average.value, average.unit)}</span>}
            {average?.value != null && high(sent) && ' · '}
            <span className="whitespace-nowrap">{high(sent)}</span>
          </GlanceTile>
        )}
        {cpu?.value != null && (
          <GlanceTile name={memory?.value != null ? 'CPU and memory' : 'CPU'} to="graphs" value={[cpu, memory].flatMap((v) => (v?.value != null ? [formatValue(Math.round(v.value), '%')] : [])).join(' · ')} state={worst(check('media_cpu_pct')?.state, check('media_memory_pct')?.state)}>
            {[load != null && `load ${formatValue(load, '')}`, used?.value != null && total?.value != null && `${bytes(used.value)} of ${bytes(total.value)}`].filter(Boolean).join(' · ')}
          </GlanceTile>
        )}
        {up?.value != null && (
          <GlanceTile name="Up for" to="history" value={uptime(up.value)}>
            since <Time at={up.at - up.value} />
          </GlanceTile>
        )}
      </ul>
      <div className="grid gap-4 xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <div className="grid min-w-0 content-start gap-4">
          {mayWatch && <NowPlaying host={host} />}
          <DayGraph title="Streams" metric="media_streams" {...graph} />
          <DayGraph title="Bandwidth sent" metric="media_bandwidth" {...graph} />
          {libraries.length > 0 && (
            <Card title="Libraries">
              <div className="overflow-x-auto">
                <table className="w-full text-sm" aria-label="Libraries">
                  <thead>
                    <tr className="border-b border-line text-left text-xs text-muted">
                      <th className="py-1.5 pr-4 font-medium">Library</th>
                      <th className="py-1.5 pr-4 text-right font-medium">Titles</th>
                      <th className="py-1.5 text-right font-medium">New in 30 days</th>
                    </tr>
                  </thead>
                  <tbody>
                    {libraries.map((l) => (
                      <tr key={l.name} className="border-b border-line/60 last:border-0">
                        <th scope="row" className="break-words py-2 pr-4 text-left font-normal">
                          {l.name}
                        </th>
                        <td className="py-2 pr-4 text-right tabular-nums">{l.titles?.toLocaleString('en-US') ?? '—'}</td>
                        <td className="py-2 text-right tabular-nums">{l.added?.toLocaleString('en-US') ?? '—'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </Card>
          )}
          <DiskTable disks={media.disks} check={(name) => check('media_storage_pct', name)} />
        </div>
        <div className="grid min-w-0 content-start gap-4 md:grid-cols-2 xl:grid-cols-1">
          <HealthCard media={media} parts={partsOf(values)} nodes={nodesOf(values)} errors={now('media_errors')?.value} warnings={now('media_warnings')?.value} failed={now('media_playback_problems_month')?.value} restart={values.find((v) => v.metric === 'media_restart_needed')?.text === 'yes'} />
          {mayWatch && <LastWatched host={host} onAll={() => onTab('watched')} />}
          <Card title="About">
            <Facts
              rows={[
                ['Type', `Media server, ${media.name}`],
                ['Version', values.find((v) => v.metric === 'media_version')?.text],
                ['Users', now('media_users')?.value],
                [
                  'Address',
                  <a key="url" href={media.url} target="_blank" rel="noopener noreferrer" className="break-all text-brand hover:underline">
                    {media.url} <span aria-hidden>↗</span>
                  </a>,
                ],
                ['Last read', media.read_at !== null && <Time key="read" at={media.read_at} style="relative" />],
              ]}
            />
          </Card>
          <Card
            title="What’s monitored"
            actions={
              <button type="button" className="text-brand hover:underline" onClick={() => onTab('services')}>
                All {services.length}
              </button>
            }
          >
            <ul className="divide-y divide-line/60 text-sm">
              {mine.map((s) => (
                <li key={s.id} className="flex items-center gap-3 py-1.5">
                  <span className="w-24 shrink-0">
                    <StateBadge of="service" state={s.state} />
                  </span>
                  <Link to={`/services/${s.id}`} className="min-w-0 break-words hover:underline">
                    {s.name}
                  </Link>
                </li>
              ))}
            </ul>
          </Card>
        </div>
      </div>
      <Card
        title="Latest events"
        actions={
          <button type="button" className="text-brand hover:underline" onClick={() => onTab('history')}>
            All history
          </button>
        }
      >
        <LatestEvents problems={problems} />
      </Card>
    </div>
  )
}

const worst = (...states: Array<string | undefined>) => ['critical', 'warning'].find((s) => states.includes(s))

function Facts({ rows }: { rows: Array<[string, ReactNode]> }) {
  return (
    <dl className="grid grid-cols-[auto_1fr] items-baseline gap-x-6 gap-y-1.5 text-sm">
      {rows
        .filter(([, v]) => v !== undefined && v !== null && v !== false && v !== '')
        .map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-muted">{k}</dt>
            <dd className="min-w-0 break-words">{v}</dd>
          </div>
        ))}
    </dl>
  )
}

/** "6 warnings"; opens them in the log of the media server. */
function LogCount({ count, level, media }: { count: number; level: 'error' | 'warning'; media: HostMedia }) {
  const text = `${count} ${level}${count === 1 ? '' : 's'}`
  const url = logUrl(media, level)
  if (!count || !url) return text
  return (
    <a href={url} target="_blank" rel="noopener noreferrer" className="whitespace-nowrap text-brand hover:underline">
      {text} <span aria-hidden>↗</span>
    </a>
  )
}

interface HealthCardProps {
  media: HostMedia
  parts: Part[]
  nodes: Part[]
  errors: number | null | undefined
  warnings: number | null | undefined
  failed: number | null | undefined
  restart: boolean
}

function HealthCard({ media, parts, nodes, errors, warnings, failed, restart }: HealthCardProps) {
  const rows: Array<[string, ReactNode]> = [
    ...[...parts, ...nodes].map((p): [string, ReactNode] => [
      p.name,
      <span key={p.name} className="flex flex-wrap items-center gap-2">
        <Chip kind={p.state === 'running' ? 'ok' : p.state === 'stopped' ? 'crit' : 'plain'}>{p.state === 'running' ? '✓ Running' : p.state === 'stopped' ? '✕ Stopped' : p.state}</Chip>
        <span className="text-muted">{p.more}</span>
      </span>,
    ]),
    [
      'Log, 24 h',
      (errors != null || warnings != null) && (
        <span key="log">
          {errors != null && <LogCount count={errors} level="error" media={media} />}
          {errors != null && warnings != null && ', '}
          {warnings != null && <LogCount count={warnings} level="warning" media={media} />}
        </span>
      ),
    ],
    ['Playback problems', failed != null && `${failed} in 30 days`],
    ['Restart', restart && 'Changed settings wait for one'],
  ]
  if (!rows.some(([, v]) => v !== false)) return null
  return (
    <Card title="Health">
      <Facts rows={rows} />
    </Card>
  )
}
