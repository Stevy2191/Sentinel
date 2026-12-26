import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { percent } from '../overview/figures'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { cx } from '../ui'
import { barsOf, dayText, linesOf, type Bar } from './day'
import type { HostDay } from './types'

const COLOR: Record<Bar['state'], string> = { up: 'bg-ok/80', down: 'bg-crit', unreachable: 'bg-unkn', planned: 'bg-brand', paused: 'bg-muted/60', unwatched: 'bg-raised' }

/** A host's last 24 hours, a bar for each half hour, and how much of it it was up. */
export function UptimeBars({ name, day }: { name: string; day: HostDay }) {
  const box = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<number | null>(null)
  const bars = barsOf(day)
  const point = (x: number) => {
    const r = box.current?.getBoundingClientRect()
    if (r) setAt(Math.max(0, Math.min(bars.length - 1, Math.floor(((x - r.left) / r.width) * bars.length))))
  }
  const bar = at === null ? undefined : bars[at]
  return (
    <div className="flex items-center gap-2">
      <div
        ref={box}
        role="img"
        aria-label={`${name}. ${dayText(day)}`}
        onPointerMove={(e) => point(e.clientX)}
        onPointerDown={(e) => point(e.clientX)}
        onPointerLeave={() => setAt(null)}
        onPointerCancel={() => setAt(null)}
        className="flex h-5 w-full min-w-[146px] gap-px md:max-w-64"
      >
        {bars.map((b, i) => (
          <span key={b.from} data-state={b.state} className={cx('min-w-0 flex-1 rounded-[1px]', COLOR[b.state], i === at && 'ring-1 ring-fg')} />
        ))}
      </div>
      <span className="w-14 shrink-0 whitespace-nowrap text-right md:w-[3.25rem] tabular-nums">{day.up_pct === null ? '—' : percent(day.up_pct)}</span>
      {bar && at !== null && <BarTip bar={bar} day={day} part={(at + 0.5) / bars.length} box={box.current} />}
    </div>
  )
}

function BarTip({ bar, day, part, box }: { bar: Bar; day: HostDay; part: number; box: HTMLElement | null }) {
  const ref = useRef<HTMLDivElement>(null)
  const zone = useTimeZone()
  useLayoutEffect(() => {
    const [a, tip] = [box?.getBoundingClientRect(), ref.current]
    if (!a || !tip) return
    const above = a.top - tip.offsetHeight - 8
    tip.style.top = `${above < 8 ? a.bottom + 8 : above}px`
    tip.style.left = `${Math.max(8, Math.min(a.left + a.width * part - tip.offsetWidth / 2, window.innerWidth - tip.offsetWidth - 8))}px`
  })
  const time = (s: number, style: 'short' | 'clock') => formatTime(new Date(s * 1000), zone, style)
  return createPortal(
    <div ref={ref} role="tooltip" className="pointer-events-none fixed left-0 top-0 z-50 whitespace-nowrap rounded-lg border border-line bg-raised px-3 py-2 text-xs tabular-nums text-fg shadow-xl">
      <p className="text-muted">
        {time(bar.from, 'short')} to {time(bar.to, 'clock')}
      </p>
      {linesOf(bar, day, zone).map((l) => (
        <p key={l} className="mt-0.5 font-medium">
          {l}
        </p>
      ))}
    </div>,
    document.body,
  )
}
