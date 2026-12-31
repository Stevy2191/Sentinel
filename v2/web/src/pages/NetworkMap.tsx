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
import { count, downOn, find, isReached, lineOf, nodeOf, openWhich, useMapChoices, useNetworkMap, type Chosen, type Grid, type MapView, type NetworkMap as Shown, type Rect } from '../map/map'
import { Legend } from '../map/Legend'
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
import { Time } from '../time/Time'
import { Button, Popover, cx, useNarrow } from '../ui'

/** At this size the devices of a site show, not one box for all of it. */
const SITE_LEAST = 0.5
/** Room for what was clicked, at the right of the map. */
const PANEL = 400

const CONTROL = 'h-10 rounded-md border border-line bg-bg px-3 text-sm text-fg'

export function NetworkMap() {
  const [params, setParams] = useSearchParams()
  const { view: own, folder: last, shows: kept, change, opened, show } = useMapView()
  const tv = useTv()
  // On a phone the choices above the map are behind a button.
  const narrow = useNarrow()
  const [looks, setLooks] = useState(false)
  const choices = useMapChoices()
  const wanted = Number(params.get('folder')) || null
  // A device that the address names shows, also when access switches are
  // turned off, until somebody changes the settings.
  const named = params.has('host')
  const view = named && !own.access ? { ...own, access: true } : own
  const which = choices.data && openWhich(choices.data, wanted, last)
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
  const switcher = which.sites > 1 && (
    <Switch
      value={shows}
      onChange={(next) => {
        show(next)
        setParams({ folder: String(which.id), view: next })
      }}
    />
  )
  return (
    <div className="flex h-full min-h-[47rem] flex-col gap-4 md:min-h-[34rem]">
      <PageHeader
        title="Network map"
        actions={
          <>
            <select aria-label="Map" className={cx(CONTROL, 'max-w-64')} value={which.id} onChange={(e) => open(Number(e.target.value))}>
              {choices.data.map((c) => (
                <option key={c.id} value={c.id}>
                  {'\u00a0\u00a0'.repeat(c.above.length) + c.name}
                </option>
              ))}
            </select>
            {narrow && (
              <Button aria-expanded={looks} onClick={() => setLooks(!looks)}>
                Options
                <span aria-hidden className="text-xs text-muted">
                  {looks ? '▴' : '▾'}
                </span>
              </Button>
            )}
            {(!narrow || looks) && (
              <>
                {shows === 'devices' && (
                  <>
                    <select aria-label="Layer" className={CONTROL} value={view.routing ? '3' : '2+3'} onChange={(e) => settings({ routing: e.target.value === '3' })}>
                      <option value="2+3">Layer 2 + 3</option>
                      <option value="3">Layer 3 only</option>
                    </select>
                    <select aria-label="Group by" className={CONTROL} value={view.group} onChange={(e) => settings({ group: e.target.value as MapView['group'] })}>
                      <option value="site">Group by site</option>
                      <option value="role">Group by role</option>
                      <option value="vlan">Group by VLAN</option>
                    </select>
                  </>
                )}
                {shows !== 'links' && (
                  <select aria-label="Color of links" className={CONTROL} value={view.color} onChange={(e) => settings({ color: e.target.value as MapView['color'] })}>
                    <option value="use">Links: utilization</option>
                    <option value="errors">Links: errors</option>
                  </select>
                )}
              </>
            )}
            <Button onClick={() => tv(`/tv/map?folder=${which.id}${which.sites > 1 ? `&view=${shows === 'links' ? 'sites' : shows}` : ''}`)}>TV mode</Button>
          </>
        }
      />
      {shows !== 'devices' ? (
        <Organization key={which.id} folder={which.id} shows={shows} color={view.color} traffic={view.traffic} onTraffic={(traffic) => change({ traffic })} switcher={switcher} />
      ) : map.data ? (
        // Another map starts from the beginning, not at the same corner.
        <Whole key={map.data.id} more={!narrow || looks} switcher={switcher} map={map.data} view={view} old={map.isError} updated={map.dataUpdatedAt} onChange={settings} />
      ) : map.isError ? (
        <ErrorState error={map.error} what="the network map" onRetry={() => void map.refetch()} />
      ) : (
        <Loading full />
      )}
    </div>
  )
}

interface WholeProps {
  /** With the buttons that a phone keeps under Options. */
  more: boolean
  switcher: ReactNode
  map: Shown
  view: MapView
  /** The last try to load it failed. */
  old: boolean
  updated: number
  onChange: (view: Partial<MapView>) => void
}

function Whole({ more, switcher, map: loaded, view, old, updated, onChange }: WholeProps) {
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
  const [words, setWords] = useState('')
  const box = useRef<HTMLDivElement>(null)
  const zoom = useZoom(box, map.drawing.width, map.drawing.height, (e) => on && (tool === 'zone' || (e.target instanceof Element && e.target.closest('[data-grab]') !== null)))
  const hits = useMemo(() => find(map, words), [map, words])
  const found = useMemo(() => (words.trim() ? new Set(hits.map((h) => h.id)) : null), [words, hits])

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
  // Enter goes from one to the next.
  const next = () => {
    const at = hits.findIndex((h) => chosen && 'device' in chosen && h.id === chosen.device)
    const hit = hits[(at + 1) % hits.length]
    if (hit) show({ device: hit.id })
  }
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
  const asked = useRef(chosen !== null)
  useEffect(() => {
    if (!zoom.ready || !asked.current) return
    asked.current = false
    show(chosen)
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
      <div className={cx('shrink-0 flex-wrap items-center gap-3 border-b border-line px-4 py-2.5 text-sm', on ? 'hidden' : 'flex')}>
        {switcher}
        <input
          type="search"
          aria-label="Find on map"
          placeholder="Find on map…"
          value={words}
          onChange={(e) => setWords(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') next()
            if (e.key === 'Escape') setWords('')
          }}
          className={cx(CONTROL, 'w-56')}
        />
        <span role="status" className="text-muted">
          {found ? (hits.length === 0 ? 'Not on this map' : `${hits.length} found`) : count(map.devices.length, 'device')}
        </span>
        {!found && down.length > 0 && (
          <Popover label={<span className="text-crit">{down.length} down</span>} title="Devices that are down" align="left">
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
          <Button aria-label="Zoom out" onClick={() => zoom.zoom(1 / 1.3)}>
            −
          </Button>
          <Button aria-label="Zoom in" onClick={() => zoom.zoom(1.3)}>
            +
          </Button>
          <Button onClick={zoom.fit}>Fit</Button>
          {more && (
            <>
              <TrafficButton on={view.traffic} onChange={(traffic) => onChange({ traffic })} />
              <Popover label="Map settings" title="Map settings">
                {() => <MapSettings map={map} view={view} onChange={onChange} />}
              </Popover>
              {map.can_edit && !map.drawing.plain && !old && (
                <Button
                  disabled={map.group !== 'site' || map.routing}
                  title={map.group !== 'site' || map.routing ? 'Group by site, with layer 2 + 3, to change the map' : undefined}
                  onClick={() => {
                    setWords('')
                    choice(null)
                    editing.begin()
                  }}
                >
                  Edit layout
                </Button>
              )}
            </>
          )}
        </div>
      </div>
      <div className="relative min-h-0 flex-1">
        <div className={cx('absolute inset-0', old && 'opacity-50 grayscale', tool && '[&_*]:!cursor-crosshair')} onClickCapture={write}>
          <Picture map={map} view={view} moving={view.traffic && !on && !old} camera={zoom.camera} box={box} dragging={zoom.dragging} chosen={there} found={found} onChoose={onChoose} onSite={site} edit={edit}>
            {on && <Held held={goal?.moved} to={goal?.rect ?? pending} from={first === null ? undefined : nodeOf(d, first)?.rect} scale={zoom.camera.scale} />}
          </Picture>
        </div>
        <div className="pointer-events-none absolute inset-y-3 right-3 w-96 max-w-[calc(100%-1.5rem)] *:pointer-events-auto">
          {on ? <EditPanel editing={editing} chosen={there} draft={draft} onDone={done} /> : <Details map={map} chosen={there} onChoose={show} />}
        </div>
      </div>
      <div className="border-t border-line px-4 py-2.5">
        <Legend color={view.color} drawn={map.links.some((l) => l.line)} reached={map.links.some(isReached)} standby={map.links.some((l) => l.redundancy)} hypervisors={map.devices.some((x) => x.kind === 'hypervisor')} traffic={view.traffic && !on} />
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
