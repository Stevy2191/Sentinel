import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { causes, fullTitle, type ProblemPage } from '../problems/problems'
import { SeverityBadge } from '../status/SeverityBadge'
import { TONES, type Tone } from '../status/states'
import { count } from '../system/health'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { cx } from '../ui'
import { byNeed, cellCount, hostsOf, look, worst, type Cell, type Site, type Surveillance } from './surveillance'

const BAR: Record<Tone, string> = { ok: 'bg-ok', warn: 'bg-warn', crit: 'bg-crit', unkn: 'bg-unkn', muted: 'bg-muted/50' }
const EDGE: Record<Tone, string> = { ok: 'border-ok/50', warn: 'border-warn', crit: 'border-crit', unkn: 'border-unkn', muted: 'border-line' }
const BOX = 'flex min-h-0 flex-col rounded-xl border border-line bg-surface p-5'
/** A wall keeps asking, so its sign-in does not run out while nothing
 * changes. */
const WALL = 60_000

/** Every site, the servers and what is wrong. It fills its place. */
export function Board({ wall }: { wall?: boolean }) {
  const board = useQuery({ queryKey: ['surveillance'], queryFn: ({ signal }) => api<Surveillance>('GET', '/surveillance', undefined, signal), meta: LIVE, refetchInterval: wall ? WALL : false })
  const sites = board.data && byNeed(board.data.sites)
  return (
    <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-2">
      <section aria-labelledby="sites" className={cx(BOX, 'max-lg:max-h-[32rem]')}>
        <h2 id="sites" className="mb-2 text-lg font-semibold">
          Sites
        </h2>
        {board.isError && !board.data && <p className="text-sm text-muted">Could not load them: {board.error.message}</p>}
        <ul className="min-h-0 flex-1 overflow-y-auto">{sites?.map((s) => <SiteRow key={s.id ?? 0} site={s} />)}</ul>
        {sites?.length === 0 && <p className="text-sm text-muted">No hosts yet.</p>}
      </section>
      <div className="flex min-h-0 flex-col gap-5">
        {board.data && board.data.servers.length > 0 && <Servers cells={board.data.servers} />}
        <Active wall={wall} />
      </div>
    </div>
  )
}

function SiteRow({ site }: { site: Site }) {
  const state = look(worst(site.cells))
  return (
    <li className="flex items-center gap-3 border-b border-line/60 py-3">
      <span aria-hidden className={cx('h-9 w-2.5 shrink-0 rounded', BAR[state.tone])} />
      <span className="w-32 shrink-0 break-words font-semibold xl:w-40">{site.name ?? 'No site'}</span>
      <span className="flex min-w-0 flex-wrap gap-2">
        {site.downtime_until ? (
          <span className={cx('rounded-full px-3 py-1 text-sm', TONES.muted)}>
            <span aria-hidden>☾</span> All in downtime until <Time at={site.downtime_until} style="day" />
          </span>
        ) : (
          site.cells.map((c) => <CellChip key={c.tag ?? 0} cell={site.cells.length === 1 ? { ...c, name: c.name ?? 'Hosts' } : c} site={site.id} />)
        )}
      </span>
    </li>
  )
}

const inWords = (c: Cell) => `${c.name ?? 'Other'}: ${c.bad > 0 ? `${c.bad} of ${count(c.hosts, 'host')} need a look, the worst is ${look(c.state).name.toLowerCase()}` : `${count(c.hosts, 'host')}, ${look(c.state).name.toLowerCase()}`}`

function CellChip({ cell: c, site }: { cell: Cell; site: number | null }) {
  const { icon, tone } = look(c.state)
  return (
    <Link to={hostsOf(c, site)} aria-label={inWords(c)} title={inWords(c)} className={cx('whitespace-nowrap rounded-full px-3 py-1 text-sm font-medium tabular-nums hover:brightness-125', TONES[tone])}>
      <span aria-hidden>{icon}</span> {c.name ?? 'Other'} {cellCount(c)}
    </Link>
  )
}

function Servers({ cells }: { cells: Cell[] }) {
  return (
    <section aria-labelledby="servers" className={cx(BOX, 'shrink-0')}>
      <h2 id="servers" className="mb-3 text-lg font-semibold">
        Servers
      </h2>
      <ul className="grid gap-3 sm:grid-cols-2">
        {cells.map((c) => {
          const { icon, tone } = look(c.state)
          return (
            <li key={c.tag ?? 0}>
              <Link to={hostsOf(c)} aria-label={inWords(c)} className={cx('flex items-start justify-between gap-3 rounded-lg border-2 px-4 py-3 hover:brightness-125', TONES[tone], EDGE[tone])}>
                <span className="min-w-0">
                  <span className="block break-words font-semibold text-fg first-letter:uppercase">{c.name ?? 'Other'}</span>
                  <span className="block text-sm tabular-nums text-fg/80">{c.bad > 0 ? `${c.bad} of ${c.hosts} need a look` : count(c.hosts, 'host')}</span>
                </span>
                <span aria-hidden>{icon}</span>
              </Link>
            </li>
          )
        })}
      </ul>
    </section>
  )
}

/** The worst that is open: no symptoms, nothing planned. */
function Active({ wall }: { wall?: boolean }) {
  const path = '/problems?suppressed=false&symptoms=false&in_downtime=false&limit=20'
  const problems = useQuery({ queryKey: ['problems', 'active', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE, refetchInterval: wall ? WALL : false })
  const page = problems.data
  return (
    <section aria-labelledby="active" className={cx(BOX, 'flex-1 max-lg:max-h-[32rem]')}>
      <h2 id="active" className="mb-2 text-lg font-semibold">
        Active problems {page && page.total > page.items.length && <span className="text-sm font-normal text-muted">the worst {page.items.length} of {page.total.toLocaleString('en-US')}</span>}
      </h2>
      {problems.isError && !page && <p className="text-sm text-muted">Could not load them: {problems.error.message}</p>}
      {page?.total === 0 && <p className="text-sm text-muted">None.</p>}
      <ul className="min-h-0 flex-1 overflow-y-auto text-sm">
        {page?.items.map((p) => (
          <li key={p.id} className="flex items-center gap-3 border-b border-line/60 py-2.5">
            <SeverityBadge severity={p.severity} />
            <span className="min-w-0 flex-1">
              <Link to={`/problems/${p.id}`} className="break-words font-medium hover:underline">
                {fullTitle(p, p.host.name)}
              </Link>
              {p.symptoms + p.hosts_cut_off > 0 && <span className="text-muted"> · {causes(p)}</span>}
              {p.acknowledged && <span className="text-ok"> · ✓ {p.acknowledged.by}</span>}
            </span>
            <span className="shrink-0 text-right text-muted">
              {p.site && `${p.site.name} · `}
              <Lasted from={p.opened_at} />
            </span>
          </li>
        ))}
      </ul>
    </section>
  )
}
