import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { TONES } from '../status/states'
import { Time } from '../time/Time'
import { Popover, Table, cx, type Column } from '../ui'
import { LegendButton } from './LegendButton'
import { count, nameOf, percent, saidBy, shortSpeed, type MapView } from './map'
import { inTrouble, looksOf, milliseconds, rowsOf, rowsWith, useSitesMap, type End, type LinkRow, type Shows, type SiteLook, type SiteOnMap, type SitesMap } from './sites'
import { SitesPicture } from './SitesPicture'
import { TrafficButton } from './TrafficButton'
import { useZoom } from './use-zoom'
import { ZoomButtons } from './ZoomButtons'

interface OrganizationProps {
  folder: number
  shows: Shows
  color: MapView['color']
  /** Dots move on the lines, as much as there is traffic. */
  traffic: boolean
  onTraffic: (on: boolean) => void
  /** What is typed at the top. */
  words: string
}

/** A map with one box per site, or the list of the links between them. */
export function Organization({ folder, shows, color, traffic, onTraffic, words }: OrganizationProps) {
  const [about, setAbout] = useState('')
  const query = useSitesMap(folder)
  const [, setParams] = useSearchParams()
  const map = query.data
  if (!map) return query.isError ? <ErrorState error={query.error} what="the map of the sites" onRetry={() => void query.refetch()} /> : <Loading full />
  const props: ViewProps = {
    map,
    color,
    traffic,
    onTraffic,
    words,
    about,
    onAbout: setAbout,
    old: query.isError ? query.dataUpdatedAt : null,
    onLinks: (about) => {
      setAbout(about)
      setParams({ folder: String(folder), view: 'links' })
    },
  }
  return shows === 'links' ? <LinksView {...props} /> : <SitesView {...props} />
}

interface ViewProps {
  map: SitesMap
  color: MapView['color']
  traffic: boolean
  onTraffic: (on: boolean) => void
  words: string
  /** When it was read last, if that is not now. */
  old: number | null
  /** What the list is about; '' for all links. */
  about: string
  onAbout: (about: string) => void
  /** Shows the links of a site; '' for all. */
  onLinks: (about: string) => void
}

/** Opens the devices of a site. */
function useOpenSite(map: SitesMap) {
  const navigate = useNavigate()
  return (id: number) => {
    const site = map.sites.find((s) => s.id === id)
    void navigate(site && site.devices > 0 ? `/map?folder=${id}&view=devices` : `/sites/${id}`)
  }
}

interface FrameProps extends ViewProps {
  looks: Map<number, SiteLook>
  /** How many there are, or were found. */
  status: string
  /** Of the list. */
  filter?: ReactNode
  /** At the right of the bar. */
  actions?: ReactNode
  children: ReactNode
}

function Frame({ map, words, old, filter, looks, status, actions, children }: FrameProps) {
  const open = useOpenSite(map)
  const trouble = inTrouble(map, looks)
  const down = trouble.filter((s) => looks.get(s.id)?.tone === 'crit').length
  return (
    <section aria-label="Map" className="flex min-h-0 flex-1 flex-col rounded-lg light-edge bg-surface">
      <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-line px-4 py-1.5 text-sm">
        <span role="status" className="text-muted">
          {status}
        </span>
        {filter}
        {!words.trim() && trouble.length > 0 && (
          <Popover label={<span className={down > 0 ? 'text-crit' : 'text-warn'}>{down > 0 ? `${down} down` : `${trouble.length} with a problem`}</span>} title="Sites with a problem" align="left" size="sm">
            {() => <SiteList sites={trouble} looks={looks} onOpen={open} />}
          </Popover>
        )}
        {old !== null && (
          <span className="font-medium text-warn">
            Not updated since <Time at={old / 1000} style="clock" />
          </span>
        )}
        {actions && <div className="ml-auto flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      <div className={cx('flex min-h-0 flex-1 flex-col', old !== null && 'opacity-50 grayscale')}>{children}</div>
    </section>
  )
}

function SitesView(props: ViewProps) {
  const { map, color, traffic, onTraffic, words, old, onLinks } = props
  const looks = useMemo(() => looksOf(map, color), [map, color])
  const open = useOpenSite(map)
  const box = useRef<HTMLDivElement>(null)
  const zoom = useZoom(box, map.drawing.width, map.drawing.height)
  const going = useRef(0)
  useEffect(() => () => window.clearTimeout(going.current), [])
  /** Closer to the site first, so that a person sees where they go. */
  const enter = (id: number) => {
    const rect = map.drawing.boxes.find((b) => b.site === id)?.rect
    if (rect) zoom.look(rect)
    going.current = window.setTimeout(() => open(id), rect ? 200 : 0)
  }
  const w = words.trim().toLowerCase()
  const hits = w ? map.sites.filter((s) => [s.name, s.label, s.head].some((n) => n?.toLowerCase().includes(w))) : []
  const status = hits.length === 0 ? count(map.sites.length, 'site') : `${hits.length} found`
  const more = map.drawing.more
  return (
    <Frame
      {...props}
      looks={looks.sites}
      status={status}
      actions={
        <>
          {more > 0 && (
            <button type="button" className="text-xs text-brand hover:underline" onClick={() => onLinks('')}>
              {count(more, 'more link is', 'more links are')} in the list
            </button>
          )}
          <LegendButton color={color} traffic={traffic} />
          <TrafficButton on={traffic} onChange={onTraffic} />
          <ZoomButtons onZoom={zoom.zoom} onFit={zoom.fit} />
        </>
      }
    >
      <div className="min-h-0 flex-1">
        <SitesPicture map={map} looks={looks} camera={zoom.camera} box={box} dragging={zoom.dragging} traffic={traffic && old === null} found={hits.length > 0 ? new Set(hits.map((h) => h.id)) : null} onSite={(id) => void (zoom.dragged() || enter(id))} onLine={(id) => void (zoom.dragged() || onLinks(nameOf(map.sites.find((s) => s.id === id) ?? { name: '', label: null })))} />
      </div>
    </Frame>
  )
}

/** Those that need a look. */
function SiteList({ sites, looks, onOpen }: { sites: SiteOnMap[]; looks: Map<number, SiteLook>; onOpen: (site: number) => void }) {
  return (
    <ul aria-label="Sites with a problem" className="max-h-56 divide-y divide-line/60 overflow-y-auto">
      {sites.map((s) => {
        const look = looks.get(s.id)
        if (!look) return null
        const what = look.what.endsWith(' down') ? look.what : look.link[0]
        return (
          <li key={s.id} className="flex items-center gap-3 py-1.5 pr-2 text-sm">
            <span aria-hidden className={look.tone === 'crit' ? 'text-crit' : 'text-warn'}>
              {look.icon}
            </span>
            <button type="button" className="min-w-0 truncate font-medium hover:underline" onClick={() => onOpen(s.id)}>
              {look.name}
            </button>
            <span className="ml-auto whitespace-nowrap text-muted">{what}</span>
          </li>
        )
      })}
    </ul>
  )
}

const COLUMNS: Column<LinkRow>[] = [
  {
    key: 'state',
    phone: 'mark',
    header: 'State',
    width: 'w-40',
    sortValue: (r) => r.state.rank,
    render: ({ state }) => (
      <span className={cx('whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium', TONES[state.tone])}>
        <span aria-hidden>{state.icon}</span> {state.word}
      </span>
    ),
  },
  {
    key: 'site',
    phone: 'title',
    header: 'Site',
    sortValue: (r) => nameOf(r.site),
    render: (r) => (
      <Link to={`/sites/${r.site.id}`} className="font-medium hover:underline">
        {nameOf(r.site)}
      </Link>
    ),
  },
  { key: 'link', header: 'Link', sortValue: (r) => r.circuit?.name ?? r.from.host?.name, render: (r) => <LinkName row={r} /> },
  { key: 'to', header: 'Goes to', sortValue: (r) => r.to.site && nameOf(r.to.site), render: (r) => <EndCell end={r.to} /> },
  { key: 'speed', header: 'Speed', align: 'right', sortValue: (r) => r.link.speed_bps, render: (r) => (r.link.speed_bps === null ? '' : shortSpeed(r.link.speed_bps)) },
  { key: 'use', header: 'Use', align: 'right', sortValue: (r) => r.used, render: (r) => (r.used === null ? '' : percent(r.used)) },
  { key: 'latency', header: 'Latency', align: 'right', sortValue: (r) => r.latency, render: (r) => (r.latency === null ? '' : milliseconds(r.latency)) },
  { key: 'by', header: 'Found by', sortValue: foundBy },
]

function foundBy(r: LinkRow): string {
  return r.link.id > 0 ? saidBy(r.link) : 'Circuit'
}

/** A device and its port, or only the site. */
function EndCell({ end }: { end: End }) {
  if (!end.host) return <>{end.site ? nameOf(end.site) : 'Another site'}</>
  return (
    <span className="whitespace-nowrap">
      <Link to={`/hosts/${end.host.id}`} className="text-brand hover:underline">
        {end.host.name}
      </Link>
      {end.port && (
        <>
          {' '}
          {end.port_id === null ? (
            end.port
          ) : (
            <Link to={`/hosts/${end.host.id}/ports/${end.port_id}`} className="hover:underline">
              {end.port}
            </Link>
          )}
        </>
      )}
    </span>
  )
}

function LinkName({ row: { circuit, from, link } }: { row: LinkRow }) {
  if (!circuit) return <EndCell end={from} />
  const name = [circuit.name, circuit.provider].filter(Boolean).join(', ')
  if (link.id < 0 && !from.host) return <>{name}</>
  return (
    <>
      <EndCell end={from} /> <span className="text-muted">{name}</span>
    </>
  )
}

function LinksView(props: ViewProps) {
  const { map, about, onAbout } = props
  const looks = useMemo(() => looksOf(map, 'use').sites, [map])
  const rows = useMemo(() => rowsOf(map), [map])
  const some = rowsWith(rows, about)
  return (
    <Frame
      {...props}
      looks={looks}
      status={count(some.length, 'link')}
      filter={
        <input
          type="search"
          aria-label="Filter the links"
          placeholder="Filter…"
          value={about}
          onChange={(e) => onAbout(e.target.value)}
          onKeyDown={(e) => e.key === 'Escape' && onAbout('')}
          className="h-8 w-56 rounded-md border border-line bg-bg px-3 text-sm text-fg"
        />
      }
    >
      {/* The frame is there already. */}
      <div className="flex min-h-0 flex-1 flex-col *:rounded-none *:border-0">
        <Table label="Links between sites" columns={COLUMNS} rows={some} rowKey={(r) => r.key} empty={rows.length === 0 ? 'No links between these sites are known. Cables show by themselves; for a circuit, choose where it leads to on the page of its site.' : 'No link goes there.'} />
      </div>
    </Frame>
  )
}
