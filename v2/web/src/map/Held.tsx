import type { Rect } from './map'

/** What someone holds, where it would go, and the device a link begins at. */
export function Held({ held, to, from, scale }: { held?: Rect; to?: Rect; from?: Rect; scale: number }) {
  const line = 2 / Math.min(1, scale)
  return (
    <g pointerEvents="none">
      {to && <rect x={to.x} y={to.y} width={to.w} height={to.h} rx={8} strokeWidth={line} strokeDasharray="6 4" className="fill-brand/15 stroke-brand" />}
      {held && <rect x={held.x} y={held.y} width={held.w} height={held.h} rx={8} className="fill-brand/30" />}
      {from && <rect x={from.x - 5} y={from.y - 5} width={from.w + 10} height={from.h + 10} rx={12} strokeWidth={line * 1.5} className="fill-none stroke-brand" />}
    </g>
  )
}
