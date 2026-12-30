import { outsideParts } from '../parts'
import type { Figures } from '../figures'
import type { PageBox } from './boxes'
import { split, sum, type BoxesData } from './data'
import { AvailabilityTable, Clock, DowntimeList, FixedList, GraphBox, NoisyList, OpenChart, OutsideNames, ProblemList, SiteHealth } from './Others'
import { Way } from './Ways'

export interface ContentsProps {
  box: Pick<PageBox, 'show' | 'style' | 'text' | 'graph'>
  /** The site that the page is about, or all. */
  site: string
  /** Of `GET /overview`. */
  figures: Figures | undefined
  /** Of `GET /overview/boxes`. */
  data: BoxesData | undefined
}

const NOTHING = { counts: null, names: null, day: null, week: null, limits: null, map: null }

/** What is inside a box. */
export function Contents({ box, site, figures, data }: ContentsProps) {
  switch (`${box.show}.${box.style}`) {
    case 'problems.list':
      return <ProblemList site={site} />
    case 'problems.chart':
      return <OpenChart figures={figures} />
    case 'problems.noisiest':
      return <NoisyList figures={figures} />
    case 'problems.fixed':
      return <FixedList site={site} />
    case 'sites.health':
      return <SiteHealth site={site} />
    case 'sites.availability':
      return <AvailabilityTable figures={figures} by="sites" />
    case 'sites.categories':
      return <AvailabilityTable figures={figures} by="categories" />
    case 'outside.names':
      return <OutsideNames />
    case 'outside.number':
      return <OutsideNumber figures={figures} />
    case 'downtime.list':
      return <DowntimeList site={site} />
    case 'extras.clock':
      return <Clock />
    case 'extras.note':
      return <p className="whitespace-pre-wrap break-words text-sm">{box.text || <span className="text-muted">An empty note.</span>}</p>
  }
  if (box.show === 'graph') return <GraphBox id={box.graph} />
  if (box.show === 'hosts' || box.show === 'services') return <Way topic={box.show} style={box.style} data={data?.[box.show] ?? NOTHING} site={site} />
  return <p className="text-sm text-muted">This version of Sentinel does not know this box.</p>
}

function OutsideNumber({ figures }: { figures: Figures | undefined }) {
  if (!figures) return <div className="h-full min-h-20 animate-pulse rounded bg-raised" />
  const parts = outsideParts(figures.outside)
  const all = sum(parts.map((p) => ({ n: p.n ?? 0 })))
  if (all === 0) return <p className="text-sm text-muted">No outside services yet.</p>
  return (
    <div className="flex h-full flex-col justify-center">
      <p className="text-6xl font-semibold tracking-tighter tabular-nums">{parts[0]?.n ?? 0}</p>
      <p className="mt-1 text-muted">of {all} OK</p>
    </div>
  )
}

/** Beside a box's title: "496 of 500 up". */
export function Total({ show, data }: { show: string; data: BoxesData | undefined }) {
  const states = show === 'hosts' || show === 'services' ? data?.[show].counts?.states : undefined
  if (!states) return null
  const s = split(show, states)
  return (
    <span className="truncate text-sm text-muted">
      {s.good.toLocaleString('en-US')} of {s.all.toLocaleString('en-US')} {show === 'hosts' ? 'up' : 'OK'}
    </span>
  )
}
