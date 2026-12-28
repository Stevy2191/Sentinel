import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { Problem } from './problems'

export interface ProblemAlerts {
  /** Why nobody is told for now. */
  pause: string | null
  escalations: Array<{
    action_id: number
    action: string
    state: 'running' | 'paused' | 'ended'
    /** `due_at` null: the step is done. */
    steps: Array<{ step: number; done_times: number; due_at: string | null }>
  }>
}

/** Who is told of a problem next. */
export const useProblemAlerts = (id: number) => useQuery({ queryKey: ['problems', id, 'alerts'], queryFn: ({ signal }) => api<ProblemAlerts>('GET', `/problems/${id}/alerts`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

const PAUSES: Record<string, string> = {
  held: 'On hold for now',
  downtime: 'None during downtime',
  alerts_off: 'Turned off for this host',
  symptom: 'None: people hear of its cause',
  suppressed: 'None while suppressed',
  flapping: 'None while it flaps',
  waiting: 'Waiting for the next check',
  restored: 'Waiting for the first check after the restore',
  acknowledged: 'Stopped: acknowledged',
}

export interface AlertLine {
  text: string
  /** When the next message goes out. */
  next?: string
}

/** What an open problem's alerts are up to: one line, or one per action. */
export function alertLines({ pause: said, escalations }: ProblemAlerts, p: Pick<Problem, 'downtime' | 'root' | 'suppressed_until'>): AlertLine[] {
  // `held`: nobody heard of it yet, for one of the other reasons.
  const pause = said !== 'held' ? said : p.downtime ? 'downtime' : p.root ? 'symptom' : p.suppressed_until ? 'suppressed' : said
  if (pause) return [{ text: PAUSES[pause] ?? 'Paused' }]
  if (escalations.length === 0) return [{ text: 'No action is about it' }]
  return escalations.map((e) => {
    const next = e.steps.filter((s) => s.due_at !== null).sort((a, b) => Date.parse(a.due_at ?? '') - Date.parse(b.due_at ?? ''))[0]
    return next?.due_at && e.state !== 'ended' ? { text: `${e.action}, step ${next.step}`, next: next.due_at } : { text: `${e.action}: every step is done` }
  })
}
