/** What an action would have done about a problem of the past. */
export interface Replay {
  matches: boolean
  /** Why nothing happens at all. */
  reason: string | null
  entries: ReplayEntry[]
  /** There is more than fits. */
  more: boolean
}

export interface ReplayEntry {
  at: string
  after_seconds: number
  /** `wait`: nobody is told, for a reason. */
  kind: 'problem' | 'repeat' | 'recovery' | 'ticket' | 'wait'
  step: number | null
  people: Array<{ name: string; channels: string[] }>
  reason: string | null
}

/** "At once", "After 1 h 30 min". */
export function afterText(seconds: number): string {
  const minutes = Math.floor(seconds / 60)
  if (minutes < 1) return 'At once'
  const parts = [
    [Math.floor(minutes / 1440), 'd'],
    [Math.floor((minutes % 1440) / 60), 'h'],
    [minutes % 60, 'min'],
  ] as const
  return `After ${parts
    .filter(([n]) => n > 0)
    .slice(0, 2)
    .map(([n, unit]) => `${n} ${unit}`)
    .join(' ')}`
}

const MOST = 6

/** "Alex Morgan (Email, ntfy), Sam Rivera (Email)". A channel that is told
 * itself is not repeated in brackets. */
export function peopleText(people: ReplayEntry['people']): string {
  const named = people.slice(0, MOST).map((p) => (p.channels.length === 1 && p.channels[0] === p.name ? p.name : `${p.name} (${p.channels.join(', ')})`))
  return named.join(', ') + (people.length > MOST ? ` and ${people.length - MOST} more` : '')
}
