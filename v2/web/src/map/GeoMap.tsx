import { useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router'
import type { Tone } from '../status/states'
import { Button, cx } from '../ui'
import { CLOSEST, RADIUS, around, onWorld, spots, tilesFor, type Pin, type Spot } from './geo'
import { lineLook, type MapLink, type Places } from './map'
import { linesOf } from './sites'
import { useZoom } from './use-zoom'

export interface Place {
  id: number
  name: string
  latitude: number
  longitude: number
  tone: Tone
  icon: string
  /** How it is, in words. */
  state: string
}

const FILL: Record<Tone, string> = { ok: 'fill-ok', warn: 'fill-warn', crit: 'fill-crit', unkn: 'fill-unkn', muted: 'fill-muted' }
const LABEL_HEIGHT = 20
const STROKE = { ok: 'stroke-ok', warn: 'stroke-warn', crit: 'stroke-crit', unkn: 'stroke-unkn', muted: 'stroke-muted', drawn: 'stroke-brand' }

/** Sites where they are, and the links between them. */
export function GeoMap({ places, links, tiles, now }: { places: Place[]; links: Places['links']; tiles: Places['tiles']; now: number }) {
  const box = useRef<HTMLDivElement>(null)
  const navigate = useNavigate()
  const [open, setOpen] = useState<number | null>(null)
  const [failed, setFailed] = useState(false)
  const [loaded, setLoaded] = useState(false)
  const world = useMemo(() => new Map(places.map((p) => [p.id, onWorld(p.latitude, p.longitude)])), [places])
  const all = around([...world.values()])
  const { camera, size, ready, dragging, dragged, zoom, fit, look } = useZoom(box, all.w, all.h, undefined, { least: 4, most: CLOSEST, fit: 2 ** 15, pad: 70, doubles: tiles !== null && !failed })
  const by = new Map(places.map((p) => [p.id, p]))
  const pins: Pin[] = places.map((p) => {
    const at = world.get(p.id) ?? { x: 0, y: 0 }
    return { id: p.id, name: p.name, tone: p.tone, x: camera.x + (at.x - all.x) * camera.scale, y: camera.y + (at.y - all.y) * camera.scale }
  })
  const shown = ready ? spots(pins, size) : []
  const step = tiles ? 2 : 1.5

  const choose = (s: Spot) => {
    if (dragged()) return
    const first = s.pins[0]
    if (first && s.pins.length === 1) {
      void navigate(`/sites/${first.id}`)
      return
    }
    const part = around(s.pins.flatMap((p) => world.get(p.id) ?? []))
    // Some stand at the same place, however close one looks.
    if (Math.max(part.w, part.h) * CLOSEST < 4 * RADIUS) setOpen(open === first?.id ? null : (first?.id ?? null))
    else look({ ...part, x: part.x - all.x, y: part.y - all.y })
  }

  return (
    <div className="relative h-full w-full overflow-hidden rounded-md border border-line bg-bg">
      <div ref={box} role="group" aria-label="Map of the sites" className={cx('absolute inset-0 touch-none select-none', dragging ? 'cursor-grabbing' : 'cursor-grab')}>
        {tiles && ready && !failed && (
          <div className="map-tiles pointer-events-none absolute inset-0" aria-hidden>
            {tilesFor(tiles.url, size, { x: camera.x - all.x * camera.scale, y: camera.y - all.y * camera.scale }, camera.scale).map((t) => (
              <img
                key={t.url}
                src={t.url}
                alt=""
                draggable={false}
                // Map servers want to know which site asks; the page is not named.
                referrerPolicy="strict-origin-when-cross-origin"
                className="absolute max-w-none"
                style={{ left: t.x, top: t.y, width: t.w, height: t.h }}
                onLoad={() => setLoaded(true)}
                onError={() => !loaded && setFailed(true)}
              />
            ))}
          </div>
        )}
        <svg className="absolute inset-0 h-full w-full">
          {between(shown, links, now).map(([a, b, cables]) => {
            const line = lineLook(cables, 'use', now)
            const names = `${a.label} to ${b.label}`
            return (
              <line key={`${a.pins[0]?.id}-${b.pins[0]?.id}`} x1={a.x} y1={a.y} x2={b.x} y2={b.y} strokeWidth={3} strokeDasharray={line.dash === 'broken' ? '6 4' : line.dash === 'guess' ? '2 3' : undefined} className={STROKE[line.tone]}>
                <title>{[names, line.words[0]].filter(Boolean).join(', ')}</title>
              </line>
            )
          })}
          {shown.map((s) => {
            const first = by.get(s.pins[0]?.id ?? 0)
            if (!first) return null
            const words = s.pins.length === 1 ? `${first.name}, ${first.state}` : `${s.pins.map((p) => p.name).join(', ')}. The worst: ${first.state}`
            return (
              <g
                key={first.id}
                role="button"
                tabIndex={0}
                aria-label={words}
                aria-expanded={open === first.id || undefined}
                className="group cursor-pointer outline-none"
                onClick={() => choose(s)}
                onKeyDown={(e) => {
                  if (e.key !== 'Enter' && e.key !== ' ') return
                  e.preventDefault()
                  choose(s)
                }}
              >
                <title>{words}</title>
                {/* The gap between the spot and its label is part of it. */}
                {s.text && <line x1={s.x} y1={s.y} x2={s.text.x + s.text.w / 2} y2={s.text.y + s.text.h / 2} strokeWidth={LABEL_HEIGHT} className="stroke-transparent" />}
                <circle cx={s.x} cy={s.y} r={RADIUS} strokeWidth={2} className={cx(FILL[first.tone], 'stroke-surface group-hover:stroke-fg group-focus-visible:stroke-brand')} />
                <text x={s.x} y={s.y} dy="0.35em" textAnchor="middle" fontSize={12} fontWeight={700} className="fill-bg">
                  {s.pins.length > 1 ? s.pins.length : first.icon}
                </text>
                {s.text && (
                  <>
                    <rect x={s.text.x} y={s.text.y} width={s.text.w} height={s.text.h} rx={4} className="fill-surface" />
                    <text x={s.text.x + s.text.w / 2} y={s.text.y + s.text.h / 2} dy="0.35em" textAnchor="middle" fontSize={12} fontWeight={500} className="fill-fg">
                      {s.label}
                    </text>
                  </>
                )}
              </g>
            )
          })}
        </svg>
      </div>
      {shown
        .filter((s) => s.pins[0]?.id === open && s.pins.length > 1)
        .map((s) => (
          <ul key={open} aria-label="Sites here" className="absolute z-10 max-h-48 w-56 overflow-y-auto rounded-lg border border-line bg-surface p-1 text-sm shadow-2xl" style={{ left: Math.max(4, Math.min(s.x - 112, size.w - 228)), top: Math.max(4, Math.min(s.y + RADIUS + 6, size.h - 196)) }}>
            {s.pins.map((p) => (
              <li key={p.id}>
                <button type="button" className="w-full truncate rounded px-2 py-1.5 text-left hover:bg-raised" onClick={() => void navigate(`/sites/${p.id}`)}>
                  {by.get(p.id)?.icon} {p.name}
                </button>
              </li>
            ))}
          </ul>
        ))}
      <div className="absolute left-3 top-3 flex flex-col gap-2">
        <Button aria-label="Zoom in" onClick={() => zoom(step)}>
          +
        </Button>
        <Button aria-label="Zoom out" onClick={() => zoom(1 / step)}>
          −
        </Button>
        <Button onClick={fit}>Fit</Button>
      </div>
      {tiles && !failed && tiles.credit && (
        <p className="absolute bottom-0 right-0 rounded-tl bg-surface/85 px-2 py-0.5 text-xs">
          {tiles.credit_url ? (
            <a href={tiles.credit_url} target="_blank" rel="noreferrer" className="hover:underline">
              {tiles.credit}
            </a>
          ) : (
            tiles.credit
          )}
        </p>
      )}
      {failed && (
        <p role="status" className="absolute bottom-3 left-3 rounded-md border border-warn/40 bg-surface px-3 py-1.5 text-sm">
          The background did not load.{' '}
          <button type="button" className="text-brand hover:underline" onClick={() => window.location.reload()}>
            Reload the page
          </button>
        </p>
      )}
    </div>
  )
}

/** The links between spots: those within one do not show. */
function between(shown: Spot[], links: Places['links'], now: number): Array<[Spot, Spot, MapLink[]]> {
  const at = new Map(shown.flatMap((s) => s.pins.map((p) => [p.id, s] as const)))
  const found = new Map<string, [Spot, Spot, MapLink[]]>()
  for (const l of links) {
    const [a, b] = [at.get(l.a), at.get(l.b)]
    if (!a || !b || a === b) continue
    const [i, j] = [shown.indexOf(a), shown.indexOf(b)]
    const [from, to] = i < j ? [a, b] : [b, a]
    const key = i < j ? `${i}-${j}` : `${j}-${i}`
    const one = found.get(key) ?? [from, to, []]
    one[2].push(...linesOf(l, now))
    found.set(key, one)
  }
  return [...found.values()]
}
