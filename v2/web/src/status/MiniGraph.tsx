import { useEffect, useRef, useState } from 'react'
import { Time } from '../time/Time'
import { formatValue, metricName, nearest, plot } from './graph'
import { cx } from '../ui'
import type { GraphSeries } from './types'

/** One measurement over time, with its lowest, highest and latest value.
 * Measurements never share a graph, so none needs a color of its own. */
export function MiniGraph({ series, from, to, fill, label }: { series: GraphSeries; from: number; to: number; label?: string; /** As tall as there is room. */ fill?: boolean }) {
  const box = useRef<HTMLDivElement>(null)
  const [[W, H], setSize] = useState([240, 44])
  useEffect(() => {
    if (!fill || !box.current) return
    const watch = new ResizeObserver(([e]) => e && e.contentRect.width > 20 && setSize([Math.round(e.contentRect.width) - 6, Math.round(e.contentRect.height) - 6]))
    watch.observe(box.current)
    return () => watch.disconnect()
  }, [fill])
  const [at, setAt] = useState<number | null>(null)
  const p = plot(series.points, from, to, W, H)
  if (!p) return null
  const show = (v: number) => formatValue(v, series.unit)
  // Without the pointer, the latest: dated, as it may be old.
  const point = series.points[at ?? series.points.length - 1]
  const mark = at === null ? undefined : p.xy[at]
  const end = p.xy[p.xy.length - 1]
  const name = label ?? metricName(series)
  return (
    <figure className={cx('space-y-1', fill && 'flex min-w-0 flex-col')}>
      <figcaption className="flex items-baseline justify-between gap-3 text-xs">
        <span className="text-muted">{name}</span>
        <span className="font-semibold tabular-nums text-fg">
          {show(point?.[1] ?? p.last)}
          {point && (
            <span className="ml-1 font-normal text-muted">
              at <Time at={point[0]} style="clock" />
            </span>
          )}
        </span>
      </figcaption>
      <div ref={box} className={cx(fill && 'relative min-h-12 flex-1')}>
      <svg
        role="img"
        aria-label={`${name}: ${show(p.last)} at the end, between ${show(p.low)} and ${show(p.high)}`}
        viewBox={`-3 -3 ${W + 6} ${H + 6}`}
        className={cx('block w-full text-brand', fill && 'absolute inset-0 h-full')}
        onPointerMove={(e) => {
          const box = e.currentTarget.getBoundingClientRect()
          setAt(nearest(p.xy, ((e.clientX - box.left) / box.width) * (W + 6) - 3))
        }}
        onPointerLeave={() => setAt(null)}
      >
        {/* The whole box catches the mouse, not only the line. */}
        <rect x={-3} y={-3} width={W + 6} height={H + 6} fill="transparent" />
        <line x1={0} x2={W} y1={H} y2={H} className="stroke-line" strokeWidth={1} />
        {fill && p.xy.length > 1 && <path d={`M${p.xy.map(([x, y]) => `${x} ${y}`).join('L')}L${end?.[0]} ${H}L${p.xy[0]?.[0]} ${H}Z`} fill="currentColor" fillOpacity={0.12} />}
        <path d={p.line} fill="none" stroke="currentColor" strokeWidth={1.75} strokeLinejoin="round" strokeLinecap="round" />
        {mark && <line x1={mark[0]} x2={mark[0]} y1={0} y2={H} className="stroke-muted" strokeWidth={1} />}
        {(mark ?? end) && <circle cx={(mark ?? end)?.[0]} cy={(mark ?? end)?.[1]} r={3} fill="currentColor" className="stroke-surface" strokeWidth={1.5} />}
      </svg>
      </div>
      <p className="text-xs tabular-nums text-muted">
        Lowest {show(p.low)}, highest {show(p.high)}
      </p>
    </figure>
  )
}
