import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useSearchParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Details, DeviceList } from '../map/Details'
import { count, find, isDown, lineOf, nodeOf, openWhich, useMapChoices, useNetworkMap, type Chosen, type MapView, type NetworkMap as Shown, type Rect } from '../map/map'
import { MapSettings } from '../map/MapSettings'
import { Picture } from '../map/Picture'
import { useMapView } from '../map/use-map-view'
import { useZoom } from '../map/use-zoom'
import { Time } from '../time/Time'
import { Button, Popover, cx } from '../ui'

/** Room for what was clicked, at the right of the map. */
const PANEL = 400

const CONTROL = 'h-10 rounded-md border border-line bg-bg px-3 text-sm text-fg'

export function NetworkMap() {
  const [params, setParams] = useSearchParams()
  const { view, folder: last, change, opened } = useMapView()
  const choices = useMapChoices()
  const wanted = Number(params.get('folder')) || null
  const which = choices.data && openWhich(choices.data, wanted, last)
  const map = useNetworkMap(which?.id, view)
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
  const open = (id: number) => {
    opened(id)
    setParams({ folder: String(id) })
  }
  return (
    <div className="flex h-full min-h-[34rem] flex-col gap-4">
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
            <select aria-label="Color of links" className={CONTROL} value={view.color} onChange={(e) => change({ color: e.target.value as MapView['color'] })}>
              <option value="use">Links: utilization</option>
              <option value="errors">Links: errors</option>
            </select>
          </>
        }
      />
      {map.data ? (
        // Another map starts from the beginning, not at the same corner.
        <Whole key={map.data.id} map={map.data} view={view} old={map.isError} updated={map.dataUpdatedAt} onChange={change} />
      ) : map.isError ? (
        <ErrorState error={map.error} what="the network map" onRetry={() => void map.refetch()} />
      ) : (
        <Loading full />
      )}
    </div>
  )
}

interface WholeProps {
  map: Shown
  view: MapView
  /** The last try to load it failed. */
  old: boolean
  updated: number
  onChange: (view: Partial<MapView>) => void
}

function Whole({ map, view, old, updated, onChange }: WholeProps) {
  const [params] = useSearchParams()
  const [chosen, setChosen] = useState<Chosen>(() => {
    const host = Number(params.get('host'))
    return host ? { device: host } : null
  })
  const [words, setWords] = useState('')
  const box = useRef<HTMLDivElement>(null)
  const zoom = useZoom(box, map.drawing.width, map.drawing.height)
  const hits = useMemo(() => find(map, words), [map, words])
  const found = useMemo(() => (words.trim() ? new Set(hits.map((h) => h.id)) : null), [words, hits])

  const { dragged, look } = zoom
  const choose = (next: Chosen) => {
    if (dragged()) return
    setChosen(next)
    const node = next && 'device' in next && nodeOf(map.drawing, next.device)
    if (node) zoom.reveal(node.rect, PANEL)
  }
  // The picture keeps the same function, so that moving it draws nothing anew.
  const latest = useRef(choose)
  latest.current = choose
  const onChoose = useCallback((next: Chosen) => latest.current(next), [])
  const site = useCallback((at: Rect) => void (dragged() || look(at)), [dragged, look])
  // Enter goes from one to the next.
  const next = () => {
    const at = hits.findIndex((h) => chosen && 'device' in chosen && h.id === chosen.device)
    const hit = hits[(at + 1) % hits.length]
    if (hit) show({ device: hit.id })
  }
  // What was chosen can leave the map.
  const there = chosen && ('device' in chosen ? nodeOf(map.drawing, chosen.device) : lineOf(map.drawing, chosen.link)) ? chosen : null

  // The address can name a device to show.
  const asked = useRef(chosen !== null)
  useEffect(() => {
    if (!zoom.ready || !asked.current) return
    asked.current = false
    show(chosen)
  })

  const down = map.devices.filter(isDown).sort((a, b) => a.state.localeCompare(b.state) || a.name.localeCompare(b.name, 'en', { numeric: true }))
  const show = (next: Chosen) => {
    const node = next && 'device' in next && nodeOf(map.drawing, next.device)
    setChosen(next)
    if (node) zoom.center(node.rect, PANEL)
  }

  return (
    <section aria-label="Map" className="flex min-h-0 flex-1 flex-col rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-2.5 text-sm">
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
        <div className="ml-auto flex gap-2">
          <Button aria-label="Zoom out" onClick={() => zoom.zoom(1 / 1.3)}>
            −
          </Button>
          <Button aria-label="Zoom in" onClick={() => zoom.zoom(1.3)}>
            +
          </Button>
          <Button onClick={zoom.fit}>Fit</Button>
          <Popover label="Map settings" title="Map settings">
            {() => <MapSettings map={map} view={view} onChange={onChange} />}
          </Popover>
        </div>
      </div>
      <div className="relative min-h-0 flex-1">
        <div className={cx('absolute inset-0', old && 'opacity-50 grayscale')}>
          <Picture map={map} view={view} camera={zoom.camera} box={box} dragging={zoom.dragging} chosen={there} found={found} onChoose={onChoose} onSite={site} />
        </div>
        <div className="pointer-events-none absolute inset-y-3 right-3 w-96 max-w-[calc(100%-1.5rem)] *:pointer-events-auto">
          <Details map={map} chosen={there} onChoose={show} />
        </div>
      </div>
      <Legend color={view.color} />
    </section>
  )
}

const LEGEND = {
  use: ['Under 70%', '70 to 90%', 'Over 90%'],
  errors: ['No errors', 'Under 1 per second', '1 per second or more'],
}

function Legend({ color }: { color: MapView['color'] }) {
  const [ok, warn, crit] = LEGEND[color]
  const items = [
    { name: ok, look: 'stroke-ok' },
    { name: warn, look: 'stroke-warn' },
    { name: crit, look: 'stroke-crit' },
    { name: 'Down', look: 'stroke-crit', dash: '6 4' },
    { name: 'No reading', look: 'stroke-muted' },
    { name: 'Not certain', look: 'stroke-muted', dash: '2 3' },
  ]
  return (
    <ul aria-label="Links" className="flex flex-wrap gap-x-5 gap-y-1 border-t border-line px-4 py-2.5 text-xs text-muted">
      {items.map((i) => (
        <li key={i.name} className="flex items-center gap-2">
          <svg aria-hidden width="22" height="4">
            <path d="M0 2H22" strokeWidth={3} strokeDasharray={i.dash} className={i.look} />
          </svg>
          {i.name}
        </li>
      ))}
    </ul>
  )
}
