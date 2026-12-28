import { useEffect, useMemo, useRef, useState } from 'react'
import { formatValue, withUnit } from '../status/graph'
import { xTicks, yTicks } from '../status/scale'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { cx } from '../ui'
import { lossText, shape, topOf, type LatencyPoint } from './latency'

const LEFT = 72
const RIGHT = 12
const TOP = 10
const BOTTOM = 24
/** Loss has a lane of its own below: another unit is another axis. */
const LOSS = 64
const GAP = 30

interface BandChartProps {
  points: LatencyPoint[]
  from: number
  to: number
  step: number
  onZoom?: (from: number, to: number) => void
  /** A click on a point, instead of a closer look. */
  onPick?: (point: LatencyPoint) => void
  /** The time of the point that is open. */
  picked?: number
  /** Times worth a mark. */
  marks?: Array<{ at: number; title: string }>
}

/** Best to worst as a band, the typical time as a line, and loss below. Drag
 * over a piece of it to look closer, or click on a point. */
export function BandChart({ points, from, to, step, onZoom, onPick, picked, marks = [] }: BandChartProps) {
  const zone = useTimeZone()
  const box = useRef<HTMLDivElement>(null)
  const [{ width, height }, setSize] = useState({ width: 0, height: 0 })
  const [at, setAt] = useState<number | null>(null)
  const [drag, setDrag] = useState<number | null>(null)
  useEffect(() => {
    if (!box.current) return
    const watch = new ResizeObserver(([e]) => setSize({ width: Math.round(e?.contentRect.width ?? 0), height: Math.round(e?.contentRect.height ?? 0) }))
    watch.observe(box.current)
    return () => watch.disconnect()
  }, [])

  const w = Math.max(0, width - LEFT - RIGHT)
  const h = Math.max(0, height - TOP - GAP - LOSS - BOTTOM)
  const floor = TOP + h + GAP + LOSS
  const ticks = useMemo(() => yTicks(0, topOf(points), 4), [points])
  const top = ticks.at(-1) ?? 1
  const x = (t: number) => LEFT + ((t - from) / (to - from)) * w
  const y = (v: number) => TOP + h - (Math.min(v, top) / top) * h
  const drawn = useMemo(() => {
    const x = (t: number) => LEFT + ((t - from) / (to - from)) * w
    const y = (v: number) => TOP + h - (Math.min(v, top) / top) * h
    return shape(points, step, x, y)
  }, [points, step, from, to, w, h, top])
  const wide = Math.max(2, (step / (to - from)) * w - 0.5)
  const time = (px: number) => from + (Math.min(Math.max(px - LEFT, 0), w) / Math.max(w, 1)) * (to - from)
  const over = (e: { clientX: number; currentTarget: Element }) => time(e.clientX - e.currentTarget.getBoundingClientRect().left)
  const span = to - from
  const when = (t: number, exact?: boolean) => formatTime(new Date(t * 1000), zone, span > 200 * 86_400 ? 'date' : span > 10 * 86_400 && !exact ? 'monthday' : span > 36 * 3600 ? 'short' : 'clock')
  const times = xTicks(from, to, width < 480 ? 3 : 6)
  let near: LatencyPoint | undefined
  if (at !== null) for (const p of points) if (!near || Math.abs(p.at - at) < Math.abs(near.at - at)) near = p
  if (near && at !== null && Math.abs(near.at - at) > Math.max(step * 1.5, (span / Math.max(w, 1)) * 8)) near = undefined

  return (
    <div ref={box} className="relative min-h-72 flex-1 select-none overflow-hidden">
      {w > 0 && h > 0 && (
        <svg
          role="img"
          aria-label="Time and loss of the pings"
          width={width}
          height={height}
          className="absolute inset-0 block cursor-crosshair"
          onPointerDown={(e) => {
            if (!onZoom || e.button !== 0 || e.pointerType === 'touch') return
            e.currentTarget.setPointerCapture(e.pointerId)
            setDrag(over(e))
          }}
          onClick={() => near && onPick?.(near)}
          onPointerMove={(e) => setAt(over(e))}
          onPointerLeave={() => setAt(null)}
          onPointerCancel={() => setDrag(null)}
          onPointerUp={(e) => {
            if (drag === null || !onZoom) return
            const [a, b] = [drag, over(e)].sort((m, n) => m - n) as [number, number]
            setDrag(null)
            if (x(b) - x(a) > 8 && b - a >= 300) onZoom(Math.round(a), Math.round(b))
          }}
        >
          <rect width={width} height={height} fill="transparent" />
          {ticks.map((v) => (
            <g key={v}>
              <line x1={LEFT} x2={LEFT + w} y1={y(v)} y2={y(v)} className="stroke-line" strokeOpacity={v === 0 ? 1 : 0.5} />
              <text x={LEFT - 8} y={y(v)} dy="0.32em" textAnchor="end" className="fill-muted text-xs tabular-nums">
                {withUnit(v, 'ms')}
              </text>
            </g>
          ))}
          <path d={drawn.band} className="text-brand" fill="currentColor" fillOpacity={0.28} />
          <path d={drawn.line} className="text-brand" fill="none" stroke="currentColor" strokeWidth={2} strokeLinejoin="round" />
          <text x={LEFT} y={floor - LOSS - 8} className="fill-muted text-xs">
            Lost
          </text>
          {[0, 100].map((v) => (
            <g key={v}>
              <line x1={LEFT} x2={LEFT + w} y1={floor - (LOSS * v) / 100} y2={floor - (LOSS * v) / 100} className="stroke-line" strokeOpacity={v === 0 ? 1 : 0.5} />
              <text x={LEFT - 8} y={floor - (LOSS * v) / 100} dy="0.32em" textAnchor="end" className="fill-muted text-xs tabular-nums">
                {v}%
              </text>
            </g>
          ))}
          <g className="text-crit">
            {points.map((p) => {
              const tall = p.lost ? Math.max(3, (LOSS * p.lost) / 100) : 0
              return tall > 0 && <rect key={p.at} x={x(p.at)} width={wide} y={floor - tall} height={tall} fill="currentColor" />
            })}
          </g>
          {times.map((t, i) => (
            <text key={t} x={LEFT + (w * i) / (times.length - 1)} y={height - 6} textAnchor={i === 0 ? 'start' : i === times.length - 1 ? 'end' : 'middle'} className="fill-muted text-xs tabular-nums">
              {when(t)}
            </text>
          ))}
          {marks.map((m) => (
            <g key={m.at} className="text-warn">
              <title>{m.title}</title>
              <line x1={x(m.at)} x2={x(m.at)} y1={TOP} y2={floor} stroke="currentColor" strokeDasharray="4 4" />
              <text x={x(m.at) + (x(m.at) > LEFT + w - 24 ? -4 : 4)} y={TOP + 10} textAnchor={x(m.at) > LEFT + w - 24 ? 'end' : 'start'} fill="currentColor" className="text-xs">
                ⇄
              </text>
            </g>
          ))}
          {picked !== undefined && <line x1={x(picked)} x2={x(picked)} y1={TOP} y2={floor} className="text-brand" stroke="currentColor" strokeWidth={2} />}
          {at !== null && <line x1={x(at)} x2={x(at)} y1={TOP} y2={floor} className="stroke-muted" />}
          {near && near.typical !== null && <circle cx={x(near.at)} cy={y(near.typical)} r={4} fill="currentColor" className="stroke-surface text-brand" strokeWidth={2} />}
          {drag !== null && at !== null && <rect x={Math.min(x(drag), x(at))} y={TOP} width={Math.abs(x(at) - x(drag))} height={floor - TOP} className="text-brand" fill="currentColor" fillOpacity={0.2} />}
        </svg>
      )}
      {near && at !== null && (
        <dl
          className="pointer-events-none absolute top-0 z-10 rounded-md border border-line bg-raised px-3 py-1.5 text-xs shadow-lg"
          style={x(at) < LEFT + w / 2 ? { left: x(at) + 12 } : { right: width - x(at) + 12 }}
        >
          <dt className="text-muted">{when(near.at, true)}</dt>
          {(
            [
              ['typical', near.typical],
              ['best', near.best],
              ['worst', near.worst],
              ['jitter', near.jitter],
            ] as const
          ).map(([name, v]) => v !== null && <Value key={name} name={name} value={formatValue(v, 'ms')} />)}
          <Value name="lost" value={lossText(near.lost)} bad={(near.lost ?? 0) > 0} />
        </dl>
      )}
    </div>
  )
}

function Value({ name, value, bad }: { name: string; value: string; bad?: boolean }) {
  return (
    <dd className="flex gap-1.5">
      <strong className={cx('font-semibold tabular-nums', bad && 'text-crit')}>
        {bad && '✕ '}
        {value}
      </strong>
      <span className="text-muted">{name}</span>
    </dd>
  )
}
