import { useEffect, useRef, useState } from 'react'
import { formatValue, plot, withUnit } from '../status/graph'
import { xTicks, yTicks } from '../status/scale'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { cx } from '../ui'
import { COLORS, stacked, total, valueName, type GraphLine, type GraphSpan, type Points } from './graphs'

const LEFT = 72
const RIGHT = 12
const TOP = 10
const BOTTOM = 24

interface ChartProps {
  title: string
  /** All with one unit: a graph has one axis. */
  lines: GraphLine[]
  /** Place of each value's color, when others are in another graph. */
  colors?: number[]
  from: number
  to: number
  step: number
  spans?: GraphSpan[]
  /** The same values in the time before. */
  before?: { lines: GraphLine[]; from: number }
  draw?: 'line' | 'area'
  fit?: boolean
  stack?: boolean
  sum?: boolean
  height?: number
  /** The axis goes up to here at least. */
  upTo?: number
  /** Someone dragged over a piece of time. */
  onZoom?: (from: number, to: number) => void
}

interface Drawn {
  key: string
  name: string
  color: string
  points: Points
  /** What was measured; differs from what is drawn in a stack. */
  real: Points
  dashed?: boolean
}

/** Values over time on one axis. Drag over a piece of it to look closer. */
export function Chart({ title, lines, colors, from, to, step, spans = [], before, draw = 'line', fit, stack, sum, height = 240, upTo, onZoom }: ChartProps) {
  const zone = useTimeZone()
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(0)
  const [at, setAt] = useState<number | null>(null)
  const [drag, setDrag] = useState<number | null>(null)
  useEffect(() => {
    if (!box.current) return
    const watch = new ResizeObserver(([e]) => setWidth(Math.round(e?.contentRect.width ?? 0)))
    watch.observe(box.current)
    return () => watch.disconnect()
  }, [])

  const unit = lines[0]?.unit ?? ''
  const many = new Set(lines.map((l) => l.host_id)).size > 1
  const color = (i: number) => COLORS[(colors?.[i] ?? i) % COLORS.length] ?? COLORS[0]
  const name = (l: GraphLine) => (many ? `${l.host} ${valueName(l)}` : valueName(l))
  const piled = stack ? stacked(lines.map((l) => l.points), step) : null
  const drawn: Drawn[] = lines.map((l, i) => {
    const real = l.points
    return { key: String(l.id), name: name(l), color: color(i), points: piled?.[i] ?? real, real }
  })
  if (sum && !stack && lines.length > 1) {
    const all = total(lines.map((l) => l.points), step)
    drawn.push({ key: 'total', name: 'Total', color: 'text-fg', points: all, real: all })
  }
  if (before && !stack)
    for (const [i, l] of lines.entries()) {
      const old = before.lines.find((b) => b.id === l.id)
      if (!old) continue
      const moved = old.points.map(([t, v]): [number, number] => [t - before.from + from, v])
      drawn.push({ key: `before-${l.id}`, name: `${name(l)}, before`, color: color(i), points: moved, real: moved, dashed: true })
    }

  const seen = drawn.flatMap((d) => d.points.map((p) => p[1]))
  const low = seen.length ? seen.reduce((a, b) => Math.min(a, b)) : 0
  const high = Math.max(seen.length ? seen.reduce((a, b) => Math.max(a, b)) : 1, upTo ?? -Infinity)
  const ticks = yTicks(low, high, 5, fit && !stack)
  const bottom = ticks[0] ?? 0
  const top = ticks[ticks.length - 1] ?? 1
  const w = Math.max(0, width - LEFT - RIGHT)
  const h = height - TOP - BOTTOM
  const x = (t: number) => LEFT + ((t - from) / (to - from)) * w
  const y = (v: number) => TOP + h - ((v - bottom) / (top - bottom)) * h
  const time = (px: number) => from + (Math.min(Math.max(px - LEFT, 0), w) / w) * (to - from)
  const days = to - from > 36 * 3600
  const when = (t: number, exact?: boolean) => formatTime(new Date(t * 1000), zone, to - from > 200 * 86_400 ? 'date' : to - from > 10 * 86_400 && !exact ? 'monthday' : days ? 'short' : 'clock')
  const times = xTicks(from, to, width < 480 ? 3 : 6)
  // What was measured near the pointer; nothing in a hole.
  const reach = Math.max(((to - from) / Math.max(w, 1)) * 8, step * 1.5)
  const near = (points: Points, t: number) => {
    let best: [number, number] | undefined
    for (const p of points) if (!best || Math.abs(p[0] - t) < Math.abs(best[0] - t)) best = p
    return best && Math.abs(best[0] - t) <= reach ? best : undefined
  }
  const under = at === null || w === 0 ? [] : drawn.flatMap((d) => (near(d.points, at) ? [{ ...d, spot: near(d.points, at), value: near(d.real, at)?.[1] }] : []))
  const inSpan = at === null ? [] : spans.filter((s) => s.from <= at && (s.to ?? to) >= at)
  const over = (e: { clientX: number; currentTarget: Element }) => time(e.clientX - e.currentTarget.getBoundingClientRect().left)
  const area = draw === 'area' || stack

  return (
    <div ref={box} className="relative select-none" style={{ height }}>
      {w > 0 && (
        <svg
          role="img"
          aria-label={`${title}: ${lines.map((l) => `${name(l)} between ${l.low === null ? 'nothing' : formatValue(l.low, unit)} and ${l.high === null ? 'nothing' : formatValue(l.high, unit)}`).join('; ')}`}
          width={width}
          height={height}
          className={cx('block', onZoom && 'cursor-crosshair')}
          onPointerDown={(e) => {
            if (!onZoom || e.button !== 0 || e.pointerType === 'touch') return
            e.currentTarget.setPointerCapture(e.pointerId)
            setDrag(over(e))
          }}
          onPointerMove={(e) => setAt(over(e))}
          onPointerLeave={() => setAt(null)}
          onPointerCancel={() => setDrag(null)}
          onPointerUp={(e) => {
            if (drag === null) return
            const [a, b] = [drag, over(e)].sort((m, n) => m - n) as [number, number]
            setDrag(null)
            // A click is not a drag, and less than a minute has nothing in it.
            if (x(b) - x(a) > 8 && b - a >= 60) onZoom?.(Math.round(a), Math.round(b))
          }}
        >
          <rect width={width} height={height} fill="transparent" />
          {spans.map((s) => {
            const a = Math.max(LEFT, x(s.from))
            const b = Math.min(LEFT + w, x(s.to ?? to))
            return b <= LEFT || a >= LEFT + w ? null : (
              <rect key={`${s.kind}${s.id}${s.host}`} x={a} y={TOP} width={Math.max(2, b - a)} height={h} className={s.kind === 'problem' ? 'text-crit' : 'text-muted'} fill="currentColor" fillOpacity={0.16} />
            )
          })}
          {ticks.map((v) => (
            <g key={v}>
              <line x1={LEFT} x2={LEFT + w} y1={y(v)} y2={y(v)} className="stroke-line" strokeWidth={1} strokeOpacity={v === bottom ? 1 : 0.5} />
              <text x={LEFT - 8} y={y(v)} dy="0.32em" textAnchor="end" className="fill-muted text-xs tabular-nums">
                {withUnit(v, unit)}
              </text>
            </g>
          ))}
          {times.map((t, i) => (
            <text key={t} x={LEFT + (w * i) / (times.length - 1)} y={height - 6} textAnchor={i === 0 ? 'start' : i === times.length - 1 ? 'end' : 'middle'} className="fill-muted text-xs tabular-nums">
              {when(t)}
            </text>
          ))}
          <g transform={`translate(${LEFT} ${TOP})`}>
            {drawn.map((d, i) => {
              const p = plot(d.points, from, to, w, h, [bottom, top])
              if (!p) return null
              const below = stack && i > 0 ? plot(drawn[i - 1]?.points ?? [], from, to, w, h, [bottom, top]) : null
              const floor = below ? [...below.xy].reverse().map(([a, b]) => `L${a} ${b}`).join('') : `L${p.xy[p.xy.length - 1]?.[0]} ${h}L${p.xy[0]?.[0]} ${h}`
              return (
                <g key={d.key} className={d.color}>
                  {area && !d.dashed && d.key !== 'total' && <path d={`M${p.xy.map(([a, b]) => `${a} ${b}`).join('L')}${floor}Z`} fill="currentColor" fillOpacity={stack ? 0.35 : 0.15} />}
                  <path d={p.line} fill="none" stroke="currentColor" strokeWidth={2} strokeOpacity={d.dashed ? 0.6 : 1} strokeDasharray={d.dashed ? '4 4' : undefined} strokeLinejoin="round" strokeLinecap="round" />
                </g>
              )
            })}
          </g>
          {at !== null && <line x1={x(at)} x2={x(at)} y1={TOP} y2={TOP + h} className="stroke-muted" strokeWidth={1} />}
          {under.map((d) => d.spot && <circle key={d.key} cx={x(d.spot[0])} cy={y(d.spot[1])} r={4} fill="currentColor" className={cx('stroke-surface', d.color)} strokeWidth={2} />)}
          {drag !== null && at !== null && <rect x={Math.min(x(drag), x(at))} y={TOP} width={Math.abs(x(at) - x(drag))} height={h} className="text-brand" fill="currentColor" fillOpacity={0.2} />}
        </svg>
      )}
      {at !== null && (under.length > 0 || inSpan.length > 0) && (
        <div
          className="pointer-events-none absolute top-0 z-10 max-w-72 rounded-md border border-line bg-raised px-2.5 py-1.5 text-xs shadow-lg"
          style={x(at) < LEFT + w / 2 ? { left: x(at) + 12 } : { right: width - x(at) + 12 }}
        >
          <p className="text-muted">{when(at, true)}</p>
          {under.map((d) => (
            <p key={d.key} className="flex items-center gap-2">
              <span className={cx('h-0.5 w-3 shrink-0 bg-current', d.color, d.dashed && 'opacity-60')} aria-hidden />
              <strong className="whitespace-nowrap font-semibold tabular-nums">{d.value === undefined ? '' : formatValue(d.value, unit)}</strong>
              <span className="truncate text-muted">{d.name}</span>
            </p>
          ))}
          {inSpan.slice(0, 3).map((s) => (
            <p key={`${s.kind}${s.id}`} className="mt-1 border-t border-line pt-1">
              {s.kind === 'problem' ? `Problem: ${s.host}${s.what ? `, ${s.what}` : ''}` : `Planned downtime: ${s.what}`}
            </p>
          ))}
        </div>
      )}
    </div>
  )
}
