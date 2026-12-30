import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { appliesTo } from '../../downtime/downtime'
import { When } from '../../downtime/When'
import { Chart } from '../../graphs/Chart'
import { useGraphData, useSavedGraphs, type GraphContent } from '../../graphs/graphs'
import { useOutside, byVerdict, VERDICTS } from '../../outside/outside'
import { fullTitle } from '../../problems/problems'
import { SeverityBadge } from '../../status/SeverityBadge'
import { SiteRow } from '../../surveillance/Board'
import { byNeed, useSurveillance } from '../../surveillance/surveillance'
import { formatTime } from '../../time/format'
import { Lasted } from '../../time/Lasted'
import { Time } from '../../time/Time'
import { useTimeZone } from '../../time/useTimeZone'
import { cx } from '../../ui'
import { useActiveProblems, useAhead, useFixed } from '../active'
import { percent, type Figures } from '../figures'
import { TEXT } from '../parts'
import { TrendChart } from '../Trend'

// What boxes show that are not about hosts or services. Each fills its box
// and scrolls inside it on a computer.

const ROW = 'flex items-baseline gap-3 border-b border-line/60 py-2 text-sm last:border-0'

interface Loaded {
  isError: boolean
  error: Error | null
}

/** What is there instead of a list: an error, a gray box, or "None." */
function Instead({ query, empty, none = 'None.' }: { query: Loaded; empty: boolean; none?: string }): ReactNode {
  if (query.isError) return <p className="text-sm text-muted">Could not load it: {query.error?.message}</p>
  if (empty) return <p className="text-sm text-muted">{none}</p>
  return <div className="h-full min-h-20 animate-pulse rounded bg-raised" />
}

export function ProblemList({ site }: { site: string }) {
  const query = useActiveProblems(site)
  const rows = query.data?.items
  if (!rows?.length) return <Instead query={query} empty={rows !== undefined} none="No problem needs someone." />
  return (
    <ul>
      {rows.map((p) => (
        <li key={p.id} className={cx(ROW, 'max-md:flex-wrap max-md:gap-y-0.5')}>
          <span className="w-24 shrink-0">
            <SeverityBadge severity={p.severity} />
          </span>
          <Link to={`/problems/${p.id}`} className="shrink-0 truncate font-medium hover:underline max-md:max-w-[60%] md:max-w-[50%]">
            {fullTitle(p, p.host.name)}
          </Link>
          {/* From the device: always plain text. */}
          <span className="min-w-0 flex-1 truncate text-muted max-md:order-last max-md:basis-full" title={p.output}>
            {p.output}
          </span>
          <span className="shrink-0 text-muted max-md:ml-auto">
            <Lasted from={p.opened_at} />
          </span>
        </li>
      ))}
      {(query.data?.total ?? 0) > rows.length && (
        <li className="pt-2 text-sm">
          <Link to={`/problems${site && `?folder_id=${site}`}`} className="text-brand hover:underline">
            All {query.data?.total.toLocaleString('en-US')}
          </Link>
        </li>
      )}
    </ul>
  )
}

export function FixedList({ site }: { site: string }) {
  const query = useFixed(site)
  const rows = query.data?.items
  if (!rows?.length) return <Instead query={query} empty={rows !== undefined} />
  return (
    <ul>
      {rows.map((p) => (
        <li key={p.id} className={ROW}>
          <Link to={`/problems/${p.id}`} className="min-w-0 shrink truncate font-medium hover:underline">
            {fullTitle(p, p.host.name)}
          </Link>
          <span className="min-w-0 flex-1 truncate text-muted">{p.fix ?? p.close_note}</span>
          <span className="shrink-0 text-muted">{p.closed_at && <Time at={p.closed_at} style="relative" />}</span>
        </li>
      ))}
    </ul>
  )
}

export function OpenChart({ figures }: { figures: Figures | undefined }) {
  if (!figures) return <Instead query={{ isError: false, error: null }} empty={false} />
  return (
    <div className="flex h-full flex-col max-lg:h-64">
      <TrendChart steps={figures.trend} hours={24} />
    </div>
  )
}

export function NoisyList({ figures }: { figures: Figures | undefined }) {
  if (!figures?.noisiest.length) return <Instead query={{ isError: false, error: null }} empty={figures !== undefined} none="Nothing was raised in 7 days." />
  return (
    <ul>
      {figures.noisiest.map((n) => (
        <li key={n.problem_id} className={ROW}>
          <Link to={`/problems/${n.problem_id}`} className="min-w-0 flex-1 truncate hover:underline">
            {fullTitle(n, n.host.name)}
          </Link>
          <span className="shrink-0 tabular-nums text-muted">
            {n.times.toLocaleString('en-US')} {n.times === 1 ? 'time' : 'times'}
          </span>
        </li>
      ))}
    </ul>
  )
}

export function AvailabilityTable({ figures, by }: { figures: Figures | undefined; by: 'sites' | 'categories' }) {
  const rows = figures?.availability[by]
  if (!rows?.length) return <Instead query={{ isError: false, error: null }} empty={rows !== undefined} none="Nothing is counted yet." />
  return (
    <table className="w-full text-sm tabular-nums">
      <thead className="sticky top-0 bg-surface text-muted">
        <tr className="text-right">
          <th className="pb-1.5 text-left font-normal">{by === 'sites' ? 'Site' : 'Category'}</th>
          <th className="pb-1.5 pl-3 font-normal">Hosts</th>
          <th className="pb-1.5 pl-3 font-normal">24 hours</th>
          <th className="pb-1.5 pl-3 font-normal">30 days</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((a) => (
          <tr key={a.name ?? ''} className="border-t border-line/60 text-right">
            <td className={cx('max-w-40 truncate py-1.5 text-left', a.name === null && 'text-muted')}>{a.name ?? (by === 'sites' ? 'No site' : 'No category')}</td>
            <td className="pl-3 text-muted">{a.hosts.toLocaleString('en-US')}</td>
            <td className="pl-3">{percent(a.day_pct)}</td>
            <td className="pl-3">{percent(a.month_pct)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/** `site` is a folder: the board has only sites. */
export function SiteHealth({ site }: { site: string }) {
  const query = useSurveillance()
  const rows = query.data && byNeed(query.data.sites).filter((s) => !site || String(s.id) === site)
  if (!rows?.length) return <Instead query={query} empty={rows !== undefined} none="No hosts yet." />
  return (
    <ul className="text-sm">
      {rows.map((s) => (
        <SiteRow key={s.id ?? 0} site={s} />
      ))}
    </ul>
  )
}

const VERDICT_TONE = { ok: 'text-ok', warn: 'text-warn', crit: 'text-crit', plain: 'text-muted' }

export function OutsideNames() {
  const query = useOutside()
  const rows = query.data && byVerdict(query.data)
  if (!rows?.length) return <Instead query={query} empty={rows !== undefined} none="No outside services yet." />
  return (
    <ul className="grid grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-x-8 gap-y-1.5 text-sm">
      {rows.map((s) => {
        const v = VERDICTS[s.verdict]
        return (
          <li key={s.host.id} className="flex min-w-0 items-baseline gap-3">
            <Link to={`/hosts/${s.host.id}`} className="min-w-0 truncate hover:underline">
              {s.host.name}
            </Link>
            <span className="ml-auto whitespace-nowrap text-muted">
              <span aria-hidden className={VERDICT_TONE[v.kind]}>
                {v.icon}
              </span>{' '}
              {v.word}
            </span>
          </li>
        )
      })}
    </ul>
  )
}

export function DowntimeList({ site }: { site: string }) {
  const query = useAhead(site)
  const rows = query.data
  if (!rows?.length) return <Instead query={query} empty={rows !== undefined} />
  return (
    <ul>
      {rows.map((a) => (
        <li key={a.key} className={ROW}>
          <Link to="/downtimes" className="max-w-[45%] shrink-0 truncate font-medium hover:underline">
            {a.of.reason}
          </Link>
          <span className="min-w-0 flex-1 truncate text-muted">{appliesTo(a.of)}</span>
          <span className="shrink-0 text-muted">
            {a.now ? (
              <>
                <span aria-hidden className={TEXT.brand}>
                  ◷
                </span>{' '}
                now, until <Time at={a.ends_at} style="day" />
              </>
            ) : (
              <When of={a} />
            )}
          </span>
        </li>
      ))}
    </ul>
  )
}

export function Clock() {
  const zone = useTimeZone()
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1000)
    return () => clearInterval(t)
  }, [])
  const day = new Intl.DateTimeFormat('en-US', { timeZone: zone, weekday: 'long', month: 'long', day: 'numeric' }).format(now)
  return (
    <div className="flex h-full flex-col justify-center">
      <p className="whitespace-nowrap text-4xl font-semibold tracking-tight tabular-nums">{formatTime(now, zone, 'clock')}</p>
      <p className="mt-1 text-sm text-muted">{day}</p>
    </div>
  )
}

/** A saved graph with its own look, up to now. */
export function GraphBox({ id }: { id: number | undefined }) {
  const saved = useSavedGraphs()
  const graph = saved.data?.find((g) => g.id === id)
  if (!graph) return <Instead query={saved} empty={saved.data !== undefined} none="This graph was deleted, or it is not shared with you." />
  return <Drawn title={graph.name} content={graph.content} />
}

const MINUTE = 60

function Drawn({ title, content }: { title: string; content: GraphContent }) {
  const now = () => Math.floor(Date.now() / 1000 / MINUTE) * MINUTE
  const [to, setTo] = useState(now)
  useEffect(() => {
    const t = setInterval(() => setTo(now()), 60_000)
    return () => clearInterval(t)
  }, [])
  const box = useRef<HTMLDivElement>(null)
  const [height, setHeight] = useState(0)
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const watch = new ResizeObserver(() => setHeight(el.clientHeight))
    watch.observe(el)
    return () => watch.disconnect()
  }, [])
  const data = useGraphData(content.series, to - content.hours * 3600, to)
  const lines = data.data?.lines.filter((l) => l.points.length > 0) ?? []
  const units = [...new Set(lines.map((l) => l.unit))]
  const each = Math.max(110, Math.floor((height - 12 * (units.length - 1)) / Math.max(1, units.length)))
  return (
    <div ref={box} className="h-full overflow-hidden max-lg:h-56">
      {!data.data ? (
        <Instead query={data} empty={false} />
      ) : units.length === 0 ? (
        <p className="text-sm text-muted">Nothing measured in this time.</p>
      ) : (
        height > 0 && (
          <div className="grid gap-3">
            {units.map((unit) => {
              const of = lines.filter((l) => l.unit === unit)
              return (
                <Chart key={unit} title={title} lines={of} colors={of.map((l) => content.series.indexOf(l.id))} from={data.data.from} to={data.data.to} step={data.data.step} draw={content.draw} fit={content.fit} stack={content.stack && of.length > 1} sum={content.total} height={each} />
              )
            })}
          </div>
        )
      )}
    </div>
  )
}
