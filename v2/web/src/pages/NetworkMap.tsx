import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent, type ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { useTv } from '../app/use-tv'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { Details, DeviceList } from '../map/Details'
import { again, area, gridAt, movedHosts, moves, rectOf, slotAt, unitsOf, without, withMore, type Change, type Slot } from '../map/edit'
import { EditBar, type Tool } from '../map/EditBar'
import { EditPanel, type Draft } from '../map/EditPanel'
import { count, downOn, find, isReached, lineOf, nodeOf, openWhich, useMapChoices, useNetworkMap, wholeOf, type Chosen, type Grid, type MapChoice, type MapView, type NetworkMap as Shown, type Rect } from '../map/map'
import { GoTo } from '../map/GoTo'
import { LegendButton } from '../map/LegendButton'
import { Held } from '../map/Held'
import { MapSettings } from '../map/MapSettings'
import { Organization } from '../map/Organization'
import { showsOf } from '../map/sites'
import { Picture } from '../map/Picture'
import { Switch } from '../map/Switch'
import { TrafficButton } from '../map/TrafficButton'
import { useEditing } from '../map/use-editing'
import { useGrab, type Grab } from '../map/use-grab'
import { useMapView } from '../map/use-map-view'
import { useZoom } from '../map/use-zoom'
import { ZoomButtons } from '../map/ZoomButtons'
import { Time } from '../time/Time'
import { Button, Popover, Select, cx, useNarrow } from '../ui'

/** At this size the devices of a site show, not one box for all of it. */
const SITE_LEAST = 0.5
/** Room for what was clicked, at the right of the map. */
const PANEL = 400

const COLORS = [
  { value: 'use', label: 'Utilization' },
  { value: 'errors', label: 'Errors' },
]
const LAYERS = [
  { value: '2+3', label: 'Layer 2 + 3' },
  { value: '3', label: 'Layer 3 only' },
]
const GROUPS = [
  { value: 'site', label: 'Site' },
  { value: 'role', label: 'Role' },
  { value: 'vlan', label: 'VLAN' },
]

export function NetworkMap() {
  const [params, setParams] = useSearchParams()
  const { view: own, folder: last, opens: kept, change, opened, show } = useMapView()
  const tv = useTv()
  // On a phone the choices above the map are behind a button.
  const narrow = useNarrow()
  const [looks, setLooks] = useState(false)
  const [words, setWords] = useState('')
  const choices = useMapChoices()
  const wanted = Number(params.get('folder')) || null
  // A device that the address names shows, also when access switches are
  // turned off, until somebody changes the settings.
  const named = params.has('host')
  const view = named && !own.access ? { ...own, access: true } : own
  const found = choices.data && openWhich(choices.data, wanted, last)
  const whole = choices.data && found && wholeOf(choices.data, found)
  // Without an address it opens with all sites, not inside the last one.
  const which = wanted === null ? (whole ?? found) : found
  const shows = named ? 'devices' : showsOf(which?.sites ?? 0, params.get('view'), kept)
  const map = useNetworkMap(shows === 'devices' ? which?.id : undefined, view, true)
  useCrumb(which?.name)

  if (choices.isError && !choices.data) return <ErrorState error={choices.error} what="the network map" onRetry={() => void choices.refetch()} full />
  if (!choices.data) return <Loading full />
  if (!which) {
    return (
      <EmptyState title="No network devices yet">
        Hosts with the role core, distribution, access, router or firewall show here, and those added as a network device.
      </EmptyState>
    )
  }
  const settings = (next: Partial<MapView>) => {
    if (named) setParams({ folder: String(which.id) }, { replace: true })
    change(next)
  }
  const open = (id: number) => {
    opened(id)
    setParams({ folder: String(id) })
  }
  const inside = whole !== undefined && whole.id !== which.id
  const toDevice = (host: number, site: number | null) => {
    const own = choices.data.find((c) => c.id === site)
    const here = shows === 'devices' && map.data?.devices.some((d) => d.id === host)
    setParams({ folder: String(here || !own ? which.id : own.id), view: 'devices', host: String(host) })
  }
  return (
    <div className="flex h-full min-h-[47rem] flex-col gap-3 md:min-h-[34rem]">
      <PageHeader
        title="Network map"
        actions={
          <>
            <GoTo choices={choices.data} whole={whole?.id ?? which.id} view={view} words={words} onWords={setWords} onMap={open} onDevice={toDevice} />
            {whole && (
              <Switch
                value={inside ? 'sites' : shows}
                onChange={(next) => {
                  show(next)
                  opened(whole.id)
                  setParams({ folder: String(whole.id), view: next })
                }}
              />
            )}
            {narrow && (
              <Button aria-expanded={looks} onClick={() => setLooks(!looks)}>
                Options
                <span aria-hidden className="text-xs text-muted">
                  {looks ? '▴' : '▾'}
                </span>
              </Button>
            )}
            {(!narrow || looks) && shows !== 'links' && (
              <Popover label="View" title="View">
                {() => (
                  <div className="grid gap-4 p-1">
                    <Select label="Color of links" value={view.color} options={COLORS} onChange={(e) => settings({ color: e.target.value as MapView['color'] })} />
                    {shows === 'devices' && (
                      <>
                        <Select label="Layer" value={view.routing ? '3' : '2+3'} options={LAYERS} onChange={(e) => settings({ routing: e.target.value === '3' })} />
                        <Select label="Group by" value={view.group} options={GROUPS} onChange={(e) => settings({ group: e.target.value as MapView['group'] })} />
                        {map.data && <MapSettings map={map.data} view={view} onChange={settings} />}
                      </>
                    )}
                  </div>
                )}
              </Popover>
            )}
            <Button onClick={() => tv(`/tv/map?folder=${which.id}${which.sites > 1 ? `&view=${shows === 'links' ? 'sites' : shows}` : ''}`)}>TV mode</Button>
          </>
        }
      />
      {shows !== 'devices' ? (
        <Organization key={which.id} folder={which.id} shows={shows} color={view.color} traffic={view.traffic} onTraffic={(traffic) => change({ traffic })} words={words} />
      ) : map.data ? (
        // Another map starts from the beginning, not at the same corner.
        <Whole
          key={map.data.id}
          more={!narrow || looks}
          back={inside && <BackTo whole={whole} onOpen={() => setParams({ folder: String(whole.id), view: 'sites' })} />}
          words={words}
          map={map.data}
          view={view}
          old={map.isError}
          updated={map.dataUpdatedAt}
          onChange={settings}
          onNeighbor={open}
        />
      ) : map.isError ? (
        <ErrorState error={map.error} what="the network map" onRetry={() => void map.refetch()} />
      ) : (
        <Loading full />
      )}
    </div>
  )
}

/** Out of a site again. */
function BackTo({ whole, onOpen }: { whole: MapChoice; onOpen: () => void }) {
  return (
    <Button size="sm" title={`The sites of ${whole.name}`} onClick={onOpen}>
      <span aria-hidden>←</span> All sites
    </Button>
  )
}

interface WholeProps {
  /** With the buttons that a phone keeps under Options. */
  more: boolean
  /** Leads out of a site. */
  back: ReactNode
  /** What is typed at the top. */
  words: string
  map: Shown
  view: MapView
  /** The last try to load it failed. */
  old: boolean
  updated: number
  onChange: (view: Partial<MapView>) => void
  onNeighbor: (site: number) => void
}

function Whole({ more, back, words, map: loaded, view, old, updated, onChange, onNeighbor }: WholeProps) {
  const editing = useEditing(loaded, view)
  const { map } = editing
  const on = editing.editing
  const [tool, setTool] = useState<Tool>(null)
  const [draft, setDraft] = useState<(Draft & { at?: Rect }) | null>(null)
  const [params] = useSearchParams()
  const [chosen, setChosen] = useState<Chosen>(() => {
    const host = Number(params.get('host'))
    return host ? { device: host } : null
  })
  const box = useRef<HTMLDivElement>(null)
  const zoom = useZoom(box, map.drawing.width, map.drawing.height, (e) => on && (tool === 'zone' || (e.target instanceof Element && e.target.closest('[data-grab]') !== null)))
  const hits = useMemo(() => find(map, words), [map, words])
  // What is typed can be at another site: then nothing here gets darker.
  const found = useMemo(() => (hits.length > 0 ? new Set(hits.map((h) => h.id)) : null), [hits])

  const { dragged, look } = zoom
  const choose = (next: Chosen) => {
    if (dragged()) return
    if (on && tool === 'link') {
      if (next && 'device' in next) pick(next.device)
      return
    }
    if (on) setDraft(null)
    setChosen(next)
    const node = next && 'device' in next && nodeOf(map.drawing, next.device)
    if (node) zoom.reveal(node.rect, PANEL)
  }
  // The picture keeps the same function, so that moving it draws nothing anew.
  const latest = useRef(choose)
  latest.current = choose
  const onChoose = useCallback((next: Chosen) => latest.current(next), [])
  const site = useCallback((at: Rect) => void (dragged() || look(at, SITE_LEAST)), [dragged, look])
  // What was chosen can leave the map.
  const there = chosen && isThere(map, chosen) ? chosen : null

  // Changing it by hand.
  const [first, setFirst] = useState<number | null>(null)
  const pick = (device: number) => {
    if (first === null || first === device) return setFirst(device)
    setDraft({ tool: 'link', from: first, to: device })
    setTool(null)
    setFirst(null)
  }
  const choice = (next: Tool) => {
    setTool(next)
    setFirst(null)
    setDraft(null)
    setChosen(null)
  }
  const done = () => choice(null)
  const { drawing: d } = map
  /** Where something that is held would go. */
  const target = (g: Grab) => {
    const [kind, id] = g.key.split(' ')
    const node = kind === 'device' ? nodeOf(d, Number(id)) : undefined
    const rect = node?.rect ?? d.notes.find((n) => n.id === Number(id))?.rect
    if (!rect) return null
    const middle = { x: rect.x + rect.w / 2, y: rect.y + rect.h / 2 }
    const moved = { ...rect, x: rect.x + g.to.x - g.from.x, y: rect.y + g.to.y - g.from.y }
    // A device stays in its frame.
    const grid = gridAt(d, node ? middle : { x: moved.x + rect.w / 2, y: moved.y + rect.h / 2 })
    if (!grid) return null
    const slot = slotAt(d, grid, moved)
    return { id: Number(id), node, moved, grid, slot, rect: rectOf(d, grid, slot, unitsOf(d, rect.w)) }
  }
  const move = (grid: Grid, device: number, to: Slot) => {
    const all = moves(d, grid, device, to)
    if (all.length > 0) void editing.change((p) => withMore(p, ...all))
  }
  const drop = (g: Grab) => {
    if (g.key === 'area') {
      const grid = gridAt(d, g.from)
      if (!grid) return
      const part = area(d, grid, g.from, g.to)
      setDraft({ tool: 'zone', at: rectOf(d, grid, part, part.units, part.rows), make: (name) => ({ kind: 'zone', ground: grid.ground, ...part, name }) })
      setTool(null)
      return
    }
    const t = target(g)
    if (!t) return
    if (t.node) return move(t.grid, t.id, t.slot)
    const c = map.changes.find((x) => x.id === t.id)
    const next = c && again(c, c.words)
    if (next) void editing.change((p) => withMore(without(p, t.id), { ...next, ground: t.grid.ground, ...t.slot } as Change))
  }
  const grab = useGrab(box, zoom.camera, on && !old, tool === 'zone', drop)
  const nudge = (device: number, columns: number, rows: number) => {
    const node = nodeOf(d, device)
    const grid = node && gridAt(d, { x: node.rect.x + node.rect.w / 2, y: node.rect.y + node.rect.h / 2 })
    if (!node || !grid) return
    const s = slotAt(d, grid, node.rect)
    move(grid, device, { row: Math.max(0, s.row + rows), column: Math.max(0, s.column + columns) })
  }
  const nudged = useRef(nudge)
  nudged.current = nudge
  const edit = useMemo(() => (on ? { moved: movedHosts(map), onNudge: (...a: Parameters<typeof nudge>) => nudged.current(...a) } : undefined), [on, map])
  /** A note goes where the click was. */
  const write = (e: MouseEvent) => {
    if (!on || tool !== 'note') return
    e.stopPropagation()
    const at = box.current?.getBoundingClientRect()
    if (dragged() || !at) return
    const { x, y, scale } = zoom.camera
    const point = { x: (e.clientX - at.left - x) / scale, y: (e.clientY - at.top - y) / scale }
    const grid = gridAt(d, point)
    if (!grid) return
    const slot = slotAt(d, grid, { x: point.x - d.half[0] / 2, y: point.y - 22 })
    setDraft({ tool: 'note', at: rectOf(d, grid, slot, 2), make: (text) => ({ kind: 'note', ground: grid.ground, ...slot, text }) })
    setTool(null)
  }
  const goal = grab && (grab.key === 'area' ? null : target(grab))
  const pending = grab?.key === 'area' ? { x: Math.min(grab.from.x, grab.to.x), y: Math.min(grab.from.y, grab.to.y), w: Math.abs(grab.to.x - grab.from.x), h: Math.abs(grab.to.y - grab.from.y) } : draft?.at

  // The address can name a device to show.
  const wanted = Number(params.get('host')) || null
  const asked = useRef<number | null>(null)
  useEffect(() => {
    if (!zoom.ready || asked.current === wanted) return
    asked.current = wanted
    if (wanted !== null) show({ device: wanted })
  })

  const down = downOn(map)
  const show = (next: Chosen) => {
    const node = next && 'device' in next && nodeOf(map.drawing, next.device)
    setChosen(next)
    if (node) zoom.center(node.rect, PANEL)
  }

  return (
    <section aria-label="Map" className="flex min-h-0 flex-1 flex-col rounded-lg light-edge bg-surface">
      <UnsavedGuard dirty={editing.dirty} query />
      {on && <EditBar editing={editing} tool={tool} first={map.devices.find((x) => x.id === first)} onTool={choice} onZoom={zoom.zoom} onFit={zoom.fit} />}
      <div className={cx('shrink-0 flex-wrap items-center gap-3 border-b border-line px-4 py-1.5 text-sm', on ? 'hidden' : 'flex')}>
        {back}
        {back && <h2 className="max-w-md truncate text-base font-semibold">{map.name}</h2>}
        <span role="status" className="text-muted">
          {found ? `${hits.length} found` : count(map.devices.length, 'device')}
        </span>
        {!found && down.length > 0 && (
          <Popover label={<span className="text-crit">{down.length} down</span>} title="Devices that are down" align="left" size="sm">
            {(close) => (
              <DeviceList
                label="Down"
                devices={down}
                onChoose={(c) => {
                  close()
                  show(c)
                }}
              />
            )}
          </Popover>
        )}
        {old && (
          <span className="font-medium text-warn">
            Not updated since <Time at={updated / 1000} style="clock" />
          </span>
        )}
        {map.drawing.plain && <span className="font-medium text-warn">Could not be laid out: shown as a list of boxes without links</span>}
        <div className="ml-auto flex flex-wrap gap-2 max-md:ml-0">
          <LegendButton color={view.color} drawn={map.links.some((l) => l.line)} reached={map.links.some(isReached)} standby={map.links.some((l) => l.redundancy)} hypervisors={map.devices.some((x) => x.kind === 'hypervisor')} traffic={view.traffic && !on} />
          {more && (
            <>
              <TrafficButton on={view.traffic} onChange={(traffic) => onChange({ traffic })} />
              {map.can_edit && !map.drawing.plain && !old && (
                <Button
                  size="sm"
                  disabled={map.group !== 'site' || map.routing}
                  title={map.group !== 'site' || map.routing ? 'Group by site, with layer 2 + 3, to change the map' : undefined}
                  onClick={() => {
                    choice(null)
                    editing.begin()
                  }}
                >
                  Edit layout
                </Button>
              )}
            </>
          )}
          <ZoomButtons onZoom={zoom.zoom} onFit={zoom.fit} />
        </div>
      </div>
      <div className="relative min-h-0 flex-1">
        <div className={cx('absolute inset-0', old && 'opacity-50 grayscale', tool && '[&_*]:!cursor-crosshair')} onClickCapture={write}>
          <Picture map={map} view={view} moving={view.traffic && !on && !old} camera={zoom.camera} box={box} dragging={zoom.dragging} chosen={there} found={found} onChoose={onChoose} onSite={site} onNeighbor={(id) => void (dragged() || onNeighbor(id))} edit={edit}>
            {on && <Held held={goal?.moved} to={goal?.rect ?? pending} from={first === null ? undefined : nodeOf(d, first)?.rect} scale={zoom.camera.scale} />}
          </Picture>
        </div>
        <div className="pointer-events-none absolute inset-y-3 right-3 w-96 max-w-[calc(100%-1.5rem)] *:pointer-events-auto">
          {on ? <EditPanel editing={editing} chosen={there} draft={draft} onDone={done} /> : <Details map={map} chosen={there} onChoose={show} />}
        </div>
      </div>
    </section>
  )
}

function isThere(map: Shown, c: NonNullable<Chosen>): boolean {
  if ('device' in c) return nodeOf(map.drawing, c.device) !== undefined
  if ('link' in c) return lineOf(map.drawing, c.link) !== undefined
  if ('site' in c) return map.sites.some((s) => s.id === c.site)
  return map.changes.some((x) => x.id === ('note' in c ? c.note : c.zone))
}
