import { useEffect, useRef, useState } from 'react'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import type { Limit } from '../service/kinds'
import { formatValue, metricName, nearest, plot, withUnit } from './graph'
import { xTicks, yTicks } from './scale'
import type { GraphSeries } from './types'

const LEFT = 60
const RIGHT = 12
const TOP = 10
const BOTTOM = 24

/** `to` is left out while it still goes on. */
export interface Trouble {
  from: number
  to?: number
}

interface GraphProps {
  series: GraphSeries
  from: number
  to: number
  /** Where the check warns; drawn as dashed lines when in reach. */
  limits?: Limit[]
  /** When something was wrong, in epoch seconds: red from there on. */
  trouble?: Trouble
  height?: number
}

/** One measurement over time, with axes, limits and the value under the
 * pointer. */
export function Graph({ series, from, to, limits = [], trouble, height = 200 }: GraphProps) {
  const zone = useTimeZone()
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(0)
  const [at, setAt] = useState<number | null>(null)
  useEffect(() => {
    if (!box.current) return
    const watch = new ResizeObserver(([e]) => setWidth(Math.round(e?.contentRect.width ?? 0)))
    watch.observe(box.current)
    return () => watch.disconnect()
  }, [])

  const name = metricName(series)
  const values = series.points.map((p) => p[1])
  const low = Math.min(...values)
  const high = Math.max(...values)
  // A limit far above the values would press the line flat; it is in the text.
  const reach = limits.filter((l) => l.value <= Math.max(high * 1.6, high + 1e-9))
  const ticks = yTicks(low, Math.max(high, ...reach.map((l) => l.value)))
  const top = ticks[ticks.length - 1] ?? 1
  const bottom = ticks[0] ?? 0
  const w = width - LEFT - RIGHT
  const h = height - TOP - BOTTOM
  const p = w > 0 ? plot(series.points, from, to, w, h, [bottom, top]) : null
  const y = (v: number) => TOP + h - ((v - bottom) / (top - bottom)) * h
  const x = (t: number) => LEFT + ((t - from) / (to - from)) * w
  const start = Math.max(LEFT, x(trouble?.from ?? from))
  const day = to - from > 36 * 3600
  const when = (t: number) => formatTime(new Date(t * 1000), zone, day ? 'short' : 'clock')
  const show = (v: number) => formatValue(v, series.unit)
  const mark = at === null ? undefined : p?.xy[at]
  const point = at === null ? undefined : series.points[at]
  const average = values.reduce((a, b) => a + b, 0) / values.length
  const times = xTicks(from, to, width < 480 ? 3 : 5)

  return (
    <figure>
      <figcaption className="mb-1 flex flex-wrap items-baseline gap-x-4 text-sm">
        <span className="font-medium">{name}</span>
        <span className="text-xs tabular-nums text-muted">
          Lowest {show(low)} · average {show(average)} · highest {show(high)}
        </span>
      </figcaption>
      <div ref={box} className="relative" style={{ height }}>
        {p && (
          <svg
            role="img"
            aria-label={`${name}: ${show(p.last)} at the end, between ${show(low)} and ${show(high)}, ${show(average)} on average`}
            width={width}
            height={height}
            className="block text-brand"
            onPointerMove={(e) => setAt(nearest(p.xy, e.clientX - e.currentTarget.getBoundingClientRect().left - LEFT))}
            onPointerLeave={() => setAt(null)}
          >
            <rect width={width} height={height} fill="transparent" />
            {ticks.map((v) => (
              <g key={v}>
                <line x1={LEFT} x2={LEFT + w} y1={y(v)} y2={y(v)} className="stroke-line" strokeWidth={1} strokeOpacity={v === bottom ? 1 : 0.5} />
                <text x={LEFT - 8} y={y(v)} dy="0.32em" textAnchor="end" className="fill-muted text-xs tabular-nums">
                  {withUnit(v, series.unit)}
                </text>
              </g>
            ))}
            {times.map((t, i) => (
              <text
                key={t}
                x={LEFT + (w * i) / (times.length - 1)}
                y={height - 6}
                textAnchor={i === 0 ? 'start' : i === times.length - 1 ? 'end' : 'middle'}
                className="fill-muted text-xs tabular-nums"
              >
                {i === times.length - 1 ? 'now' : when(t)}
              </text>
            ))}
            {reach.map((l) => (
              <g key={l.level} className={l.level === 'crit' ? 'text-crit' : 'text-warn'}>
                <line x1={LEFT} x2={LEFT + w} y1={y(l.value)} y2={y(l.value)} stroke="currentColor" strokeWidth={1} strokeDasharray="5 4" />
                <text x={LEFT + w - 4} y={y(l.value) - 4} textAnchor="end" fill="currentColor" className="text-xs">
                  {l.level === 'crit' ? 'Critical' : 'Warning'} {l.below ? 'below ' : ''}
                  {show(l.value)}
                </text>
              </g>
            ))}
            {trouble && x(trouble.from) < LEFT + w && x(trouble.to ?? to) > LEFT && (
              <g className="text-crit">
                <rect x={start} y={TOP} width={Math.max(1, Math.min(LEFT + w, x(trouble.to ?? to)) - start)} height={h} fill="currentColor" fillOpacity={0.15} />
                <line x1={start} x2={start} y1={TOP} y2={TOP + h} stroke="currentColor" strokeWidth={1.5} />
              </g>
            )}
            <g transform={`translate(${LEFT} ${TOP})`}>
              <path d={p.line} fill="none" stroke="currentColor" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
              {mark && (
                <>
                  <line x1={mark[0]} x2={mark[0]} y1={0} y2={h} className="stroke-muted" strokeWidth={1} />
                  <circle cx={mark[0]} cy={mark[1]} r={4} fill="currentColor" className="stroke-surface" strokeWidth={2} />
                </>
              )}
            </g>
          </svg>
        )}
        {mark && point && (
          <div
            className="pointer-events-none absolute top-0 whitespace-nowrap rounded-md border border-line bg-raised px-2.5 py-1 text-xs shadow-lg"
            style={mark[0] < w / 2 ? { left: LEFT + mark[0] + 10 } : { right: RIGHT + w - mark[0] + 10 }}
          >
            <strong className="font-semibold tabular-nums">{show(point[1])}</strong> <span className="text-muted">{when(point[0])}</span>
          </div>
        )}
      </div>
    </figure>
  )
}
