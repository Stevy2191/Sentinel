// A host's last 24 hours as bars, one for each half hour.
import { span } from '../host/triggers'
import { formatTime } from '../time/format'
import type { HostDay, NotUp } from './types'

const STEP = 1800

export interface Bar {
  from: number
  to: number
  /** What it shows: one short outage makes the whole bar red. */
  state: NotUp | 'up'
  /** What happened in it. */
  stretches: HostDay['stretches']
}

/** What wins when several things happened in the same half hour. */
const FIRST: NotUp[] = ['down', 'unreachable', 'planned', 'paused']

/** Bars begin on the hour and at half past, so the first and the last cover less. */
export function barsOf(day: HostDay): Bar[] {
  const bars: Bar[] = []
  for (let from = day.from; from < day.to; ) {
    const to = Math.min(day.to, (Math.floor(from / STEP) + 1) * STEP)
    const stretches = day.stretches.filter((s) => s.from < to && s.to > from)
    const state =
      FIRST.find((f) => stretches.some((s) => s.state === f)) ?? (stretches.some((s) => s.state === 'unwatched' && s.from <= from && s.to >= to) ? 'unwatched' : 'up')
    bars.push({ from, to, state, stretches })
    from = to
  }
  return bars
}

const WORDS: Record<NotUp, string> = { down: 'Down', unreachable: 'Could not be reached', planned: 'Planned downtime', paused: 'Paused', unwatched: 'Not added yet' }

/** What happened in a bar, a line for each: "Down 10:02 to 10:07 (5 min)". */
export function linesOf(bar: Bar, day: HostDay, zone: string): string[] {
  const clock = (s: number) => formatTime(new Date(s * 1000), zone, 'clock')
  const lines = bar.stretches
    .filter((s) => s.state !== 'unwatched' || bar.state === 'unwatched')
    .map((s) => {
      const word = WORDS[s.state]
      if (s.state === 'unwatched') return word
      const before = s.from <= day.from
      if (s.to >= day.to) return before ? `${word} all day` : `${word} since ${clock(s.from)} (${span(s.to - s.from)})`
      return before ? `${word} until ${clock(s.to)}` : `${word} ${clock(s.from)} to ${clock(s.to)} (${span(s.to - s.from)})`
    })
  return lines.length > 0 ? lines : ['Up']
}

/** The whole day in words, for those who cannot see the bars. */
export function dayText(day: HostDay): string {
  const of = (state: NotUp) => day.stretches.filter((s) => s.state === state).reduce((n, s) => n + s.to - s.from, 0)
  const parts = FIRST.filter((s) => of(s) > 0).map((s) => `${WORDS[s].toLowerCase()} for ${span(of(s))}`)
  return `Last 24 hours: ${parts.length > 0 ? parts.join(', ') : 'never down'}`
}
