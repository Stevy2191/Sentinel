import { area } from './watching'

const [W, H] = [240, 32]

interface DayAreaProps {
  name: string
  points: Array<[at: number, value: number]>
  /** When they were asked for, in milliseconds. */
  until: number
  /** The highest one, in words. */
  most: (value: number) => string
  title?: string
}

/** The last 24 hours of a value in a row of a list. */
export function DayArea({ name, points, until, most, title = '' }: DayAreaProps) {
  const drawn = area(points, until / 1000, W, H)
  if (!drawn) return <span className="text-muted">Nothing</span>
  const top = most(points.reduce((m, p) => Math.max(m, p[1]), 0))
  return (
    <svg role="img" aria-label={`${name}: up to ${top}`} viewBox={`0 -1 ${W} ${H + 2}`} preserveAspectRatio="none" className="block h-9 w-full min-w-40 text-brand">
      <title>{`Up to ${top}${title}`}</title>
      <path d={drawn.fill} fill="currentColor" fillOpacity={0.2} />
      <path d={drawn.line} fill="none" stroke="currentColor" strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
    </svg>
  )
}
