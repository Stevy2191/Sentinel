import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { can, useMe } from '../auth/session'
import { PortDialog } from '../devices/PortDialog'
import { usePorts, type KnownDevice, type Port } from '../devices/ports'
import { useHostStatus, type Host } from '../host/host'
import { Time } from '../time/Time'
import { Card } from '../ui'
import { LayoutDialog } from './LayoutDialog'
import { PanelLegend, SimplePanel } from './SimplePanel'
import { DRAWINGS } from './drawings/registry'
import './drawings/drawings.css'
import { panelOf, type Unit } from './layout'
import { useSavedPanel } from './saved'
import { useRealistic } from './use-realistic'

/** Below this the numbers on a drawing cannot be read. */
const SMALLEST = 0.55
const LARGEST = 1.3
/** Every port is read at least every 5 minutes. */
const OLD = 20 * 60

/** The front of a switch or a router, with its ports as they are now. */
export function FrontPanel({ host, device }: { host: Host; device: KnownDevice }) {
  const ports = usePorts(host.id).data
  const state = useHostStatus(host.id).data?.state
  const saved = useSavedPanel(device.facts.model)
  const mayFix = can(useMe(), 'settings.manage')
  const [realistic, setRealistic] = useRealistic()
  const [open, setOpen] = useState<number | null>(null)
  const [fixing, setFixing] = useState(false)
  const [box, width] = useWidth()
  const units = useMemo(() => panelOf(ports ?? [], { model: device.facts.model, description: device.description, saved: saved?.groups }), [ports, device, saved])
  if (!ports || units.reduce((n, u) => n + u.main.size, 0) < 2) return null

  // The drawing of it, where there is room for one.
  const drawingOf = (u: Unit) => {
    const entry = u.drawing ? DRAWINGS[u.drawing] : undefined
    const scale = entry && Math.min(LARGEST, width / entry.width)
    return entry && scale && scale >= SMALLEST ? { entry, scale } : null
  }
  const read = Math.max(0, ...ports.map((p) => p.read_at ?? 0))
  const silent = host.state !== 'enabled' || state === 'down' || state === 'unreachable'
  const dark = silent || (read > 0 && Date.now() / 1000 - read > OLD)
  const shown = ports.find((p) => p.id === open)
  const onOpen = (p: Port) => setOpen(p.id)
  const possible = units.map(drawingOf)
  const drawn = realistic ? possible : units.map(() => null)
  return (
    <Card
      tight
      title="Front panel"
      detail={dark && (read > 0 ? <>last read <Time at={read} style="relative" /></> : 'not read now')}
      actions={
        <>
          {mayFix && device.facts.model && units.every((u) => u.numbered) && drawn.includes(null) && (
            <button type="button" className="text-brand hover:underline" onClick={() => setFixing(true)}>
              Fix layout
            </button>
          )}
          {possible.some(Boolean) && (
            <button type="button" className="text-brand hover:underline" onClick={() => setRealistic(!realistic)}>
              {realistic ? 'Simple view' : 'Realistic view'}
            </button>
          )}
        </>
      }
    >
      <div ref={box} className="grid gap-4">
        {units.map((u, i) => {
          const as = drawn[i]
          const Drawing = as?.entry.component
          return (
            <div key={u.unit} className="min-w-0">
              {u.label && <p className="mb-1.5 text-xs font-semibold text-muted">{u.label}</p>}
              {as && Drawing ? (
                <div className="mx-auto" style={{ width: as.entry.width * as.scale, height: as.entry.height * as.scale }}>
                  <div className="rf" style={{ width: as.entry.width, height: as.entry.height, transform: `scale(${as.scale})`, transformOrigin: '0 0' }}>
                    <Drawing unit={u} dark={dark} onOpen={onOpen} />
                  </div>
                </div>
              ) : (
                <SimplePanel unit={u} dark={dark} onOpen={onOpen} />
              )}
            </div>
          )
        })}
      </div>
      {drawn.includes(null) && !dark && <PanelLegend />}
      {shown && <PortDialog host={host.id} port={shown} onClose={() => setOpen(null)} />}
      {fixing && device.facts.model && <LayoutDialog model={device.facts.model} device={device} ports={ports} saved={saved} onClose={() => setFixing(false)} />}
    </Card>
  )
}

function useWidth() {
  const ref = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(0)
  // It is there only once the ports are, so look after every render.
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const watch = new ResizeObserver(([e]) => setWidth(e?.contentRect.width ?? 0))
    watch.observe(el)
    return () => watch.disconnect()
  })
  return [ref, width] as const
}
