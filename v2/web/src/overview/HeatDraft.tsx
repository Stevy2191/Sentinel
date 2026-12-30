import { useSearchParams } from 'react-router'
import { cx } from '../ui'

// DRAFT for the owner to look at, not for release: the shades and the history
// are made up here. The server has to send them before this can be used.

const BAD = { crit: 'rgb(var(--crit))', warn: 'rgb(var(--warn))', unkn: 'rgb(var(--unkn))', brand: 'transparent' }

function rand(seed: number) {
  let a = seed
  return () => {
    a = (a * 1664525 + 1013904223) % 4294967296
    return a / 4294967296
  }
}

export interface HeatPart {
  n: number | undefined
  tone: string
}

/** 'limit': one square each. 'blue': the same in blue. 'week': one square an hour. */
export function useHeat(): string | null {
  return useSearchParams()[0].get('heat')
}

export function Heat({ name, kind, parts }: { name: string; kind: string; parts: HeatPart[] }) {
  return kind === 'week' ? <Week name={name} /> : <Each name={name} blue={kind === 'blue'} parts={parts} />
}

function Each({ name, blue, parts }: { name: string; blue: boolean; parts: HeatPart[] }) {
  const all = parts.reduce((n, p) => n + (p.n ?? 0), 0)
  const small = all > 400
  const next = rand(name === 'Hosts' ? 11 : 42)
  const at = new Map<number, string>()
  for (const p of parts) {
    const color = BAD[p.tone as keyof typeof BAD]
    if (!color) continue
    for (let i = 0; i < (p.n ?? 0); i++) {
      let k = Math.floor(next() * all)
      while (at.has(k)) k = (k + 1) % all
      at.set(k, color)
    }
  }
  const token = blue ? '--brand' : '--ok'
  // Most are far from their limit, a few are close.
  const shade = () => {
    const r = next()
    return [0.14, 0.26, 0.42, 0.62, 0.9][r < 0.42 ? 0 : r < 0.7 ? 1 : r < 0.87 ? 2 : r < 0.96 ? 3 : 4]
  }
  return (
    <>
      <div aria-hidden className={cx('mt-3 grid', small ? 'gap-0.5' : 'gap-[3px]')} style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${small ? 7 : 17}px, 1fr))` }}>
        {Array.from({ length: all }, (_, i) => {
          const s = shade()
          return <span key={i} className={cx('aspect-square', small ? 'rounded-[1.5px]' : 'rounded-[3px]')} style={{ boxShadow: at.get(i) === BAD.brand ? 'inset 0 0 0 1.5px rgb(var(--brand))' : undefined, background: at.get(i) ?? `rgb(var(${token}) / ${s})` }} />
        })}
      </div>
      <p className="mt-2.5 flex items-center gap-1.5 text-xs text-muted">
        Far from its limit
        {[0.14, 0.26, 0.42, 0.62, 0.9].map((s) => (
          <span key={s} aria-hidden className="h-2.5 w-2.5 rounded-sm" style={{ background: `rgb(var(${token}) / ${s})` }} />
        ))}
        Close to it
      </p>
    </>
  )
}

const DAYS = ['Wed', 'Thu', 'Fri', 'Sat', 'Sun', 'Mon', 'Today']

function Week({ name }: { name: string }) {
  const next = rand(name === 'Hosts' ? 5 : 23)
  const busy = name === 'Hosts' ? 0.1 : 0.24
  let run = 0
  const heat = Array.from({ length: 7 * 24 }, (_, i) => {
    if (i > 6 * 24 + 20) return -1
    if (i >= 6 * 24 + 20) return 4
    if (run > 0) run--
    else if (next() < busy) run = 1 + Math.floor(next() * 3)
    return run > 0 ? 1 + Math.floor(next() * 2.6) : 0
  })
  const color = (h: number) => (h < 0 ? 'transparent' : h === 0 ? 'rgb(var(--raised))' : `rgb(var(--crit) / ${[0, 0.28, 0.5, 0.75, 1][h]})`)
  return (
    <>
      <div aria-hidden className="mt-3 grid grid-cols-[2.75rem_minmax(0,1fr)] gap-y-[3px] text-xs leading-none text-muted">
        {DAYS.map((d, y) => (
          <div key={d} className="contents">
            <span className="self-center">{d}</span>
            <span className="grid grid-cols-[repeat(24,minmax(0,1fr))] gap-[3px]">
              {heat.slice(y * 24, y * 24 + 24).map((h, x) => (
                <span key={x} className="h-[17px] rounded-[3px]" style={{ background: color(h), boxShadow: h < 0 ? 'inset 0 0 0 1px rgb(var(--line) / .5)' : undefined }} />
              ))}
            </span>
          </div>
        ))}
        <span />
        <span className="mt-1.5 flex justify-between">
          <span>12 AM</span>
          <span>6 AM</span>
          <span>12 PM</span>
          <span>6 PM</span>
          <span>12 AM</span>
        </span>
      </div>
      <p className="mt-2.5 flex items-center gap-1.5 text-xs text-muted">
        No trouble
        {[0, 1, 2, 3, 4].map((h) => (
          <span key={h} aria-hidden className="h-2.5 w-2.5 rounded-sm" style={{ background: color(h) }} />
        ))}
        Most trouble
      </p>
    </>
  )
}
