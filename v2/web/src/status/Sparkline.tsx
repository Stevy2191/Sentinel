import { plot } from './graph'

const W = 240
const H = 36

/** A percentage over time as a bare line, from 0 to 100, beside its number. */
export function Sparkline({ points, from, to, name }: { points: Array<[number, number]>; from: number; to: number; name: string }) {
  const p = plot(points, from, to, W, H, [0, 100])
  if (!p) return null
  return (
    <svg role="img" aria-label={`${name}: between ${Math.round(p.low)}% and ${Math.round(p.high)}%`} viewBox={`0 -2 ${W} ${H + 4}`} preserveAspectRatio="none" className="mt-3 block h-10 w-full text-brand">
      <line x1={0} x2={W} y1={H} y2={H} className="stroke-line" vectorEffect="non-scaling-stroke" />
      <path d={p.line} fill="none" stroke="currentColor" strokeWidth={1.75} strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
    </svg>
  )
}
