import { useMemo } from 'react'
import { formatValue } from '../status/graph'
import { lossText, shape, summary, topOf, type LatencyPoint } from './latency'

const W = 600
const H = 56

/** The band of a target in a row of the list. */
export function Strip({ name, points, step, from, to }: { name: string; points: LatencyPoint[]; step: number; from: number; to: number }) {
  const drawn = useMemo(() => {
    const top = topOf(points)
    const x = (t: number) => ((t - from) / (to - from)) * W
    const y = (v: number) => H - 2 - (Math.min(v, top) / top) * (H - 4)
    return { ...shape(points, step, x, y), x }
  }, [points, step, from, to])
  const s = summary(points)
  const wide = Math.max(1.5, (step / (to - from)) * W)
  if (points.length === 0) return <span className="text-sm text-muted">Nothing measured yet</span>
  return (
    <svg role="img" aria-label={`${name}: typically ${s.typical === null ? 'no answer' : formatValue(s.typical, 'ms')}, ${lossText(s.lost)} lost`} viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" className="block h-14 w-full">
      <path d={drawn.band} className="text-brand" fill="currentColor" fillOpacity={0.28} />
      <path d={drawn.line} className="text-brand" fill="none" stroke="currentColor" strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
      <g className="text-crit">
        {points.map((p) => p.lost !== null && p.lost > 0 && <rect key={p.at} x={drawn.x(p.at)} width={wide} y={H - Math.max(4, (H * p.lost) / 100)} height={Math.max(4, (H * p.lost) / 100)} fill="currentColor" />)}
      </g>
    </svg>
  )
}

/** What the colors mean. */
export function Key({ lost = false }: { lost?: boolean }) {
  return (
    <p className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">
      <span className="flex items-center gap-1.5">
        <span className="h-2.5 w-3.5 rounded-sm bg-brand/30" aria-hidden /> best to worst
      </span>
      <span className="flex items-center gap-1.5">
        <span className="h-0.5 w-3.5 bg-brand" aria-hidden /> typical
      </span>
      {lost && (
        <span className="flex items-center gap-1.5">
          <span className="h-2.5 w-3.5 rounded-sm bg-crit" aria-hidden /> lost
        </span>
      )}
    </p>
  )
}
