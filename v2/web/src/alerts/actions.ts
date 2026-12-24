import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { andUp } from './media'

export type Condition = { not?: boolean } & (
  | { kind: 'severity'; at_least: Severity }
  | { kind: 'folder' | 'host_group' | 'host'; ids: number[] }
  | { kind: 'tag'; group_id: number; choice_ids: number[] }
  | { kind: 'service'; names: string[] }
  | { kind: 'problem'; text: string }
  | { kind: 'time_period'; id: number }
)
export type ConditionKind = Condition['kind']

export type Recipient = { kind: 'everyone' } | { kind: 'group' | 'on_call' | 'user' | 'channel'; id: number }

export interface SendStep {
  kind: 'send'
  after_minutes: number
  to: Recipient[]
  /** Empty: over all of a person's media. */
  channel_ids: number[]
  /** Null: once. */
  repeat_minutes: number | null
  /** Null: until acknowledged or over. */
  repeat_times: number | null
  when_acknowledged: boolean
}

/** Opens a ticket at the service desk. */
export interface TicketStep {
  kind: 'ticket'
  after_minutes: number
  when_acknowledged: boolean
}

export type Step = SendStep | TicketStep

export type Update = 'acknowledged' | 'worse' | 'comment'

/** What people set. */
export interface ActionInput {
  name: string
  enabled: boolean
  conditions: Condition[]
  /** `all`, `any`, or a formula with their letters. */
  combine: string
  steps: Step[]
  /** Those who were told hear that it is over. */
  recovery: boolean
  updates: Update[]
}

export interface Action extends ActionInput {
  id: number
  /** It cannot be deleted. */
  built_in: boolean
  /** Problems it is at work on now. */
  running: number
}

export const useActions = () => useQuery({ queryKey: ['alert-actions'], queryFn: ({ signal }) => api<Action[]>('GET', '/alert-actions', undefined, signal) })

export const KINDS: Array<{ value: ConditionKind; label: string }> = [
  { value: 'severity', label: 'Severity' },
  { value: 'folder', label: 'Folder or site' },
  { value: 'tag', label: 'Tag' },
  { value: 'host_group', label: 'Host group' },
  { value: 'host', label: 'Host' },
  { value: 'service', label: 'Service' },
  { value: 'problem', label: 'Text' },
  { value: 'time_period', label: 'Time' },
]

export function emptyCondition(kind: ConditionKind): Condition {
  switch (kind) {
    case 'severity':
      return { kind, at_least: 'high' }
    case 'folder':
    case 'host_group':
    case 'host':
      return { kind, ids: [] }
    case 'tag':
      return { kind, group_id: 0, choice_ids: [] }
    case 'service':
      return { kind, names: [] }
    case 'problem':
      return { kind, text: '' }
    case 'time_period':
      return { kind, id: 0 }
  }
}

export const newStep = (after_minutes = 0): SendStep => ({ kind: 'send', after_minutes, to: [], channel_ids: [], repeat_minutes: null, repeat_times: null, when_acknowledged: false })

export const ticketStep = (after_minutes = 0): TicketStep => ({ kind: 'ticket', after_minutes, when_acknowledged: true })

export const newAction = (): ActionInput => ({
  name: '',
  enabled: true,
  conditions: [emptyCondition('severity')],
  combine: 'all',
  steps: [{ ...newStep(), repeat_minutes: 30 }],
  recovery: true,
  updates: ['acknowledged', 'worse'],
})

/** Only what people set, as the API takes it. */
export const inputOf = ({ name, enabled, conditions, combine, steps, recovery, updates }: ActionInput): ActionInput => ({ name, enabled, conditions, combine, steps, recovery, updates })

/** Conditions are called A, B, C... */
export const letter = (i: number): string => String.fromCharCode(65 + i)

/** "At once", "after 2 h", "after 45 min". */
export function span(minutes: number): string {
  if (minutes % 1440 === 0) return `${minutes / 1440} d`
  return minutes % 60 === 0 ? `${minutes / 60} h` : `${minutes} min`
}

/** Names for the ids in an action; undefined while they load. */
export interface Names {
  folder: (id: number) => string | undefined
  host_group: (id: number) => string | undefined
  tag: (group: number, choice: number) => string | undefined
  time_period: (id: number) => string | undefined
  group: (id: number) => string | undefined
  /** "On call: Network team". */
  on_call: (id: number) => string | undefined
  user: (id: number) => string | undefined
  channel: (id: number) => string | undefined
}

const list = (names: Array<string | undefined>, noun: string, most = 2): string => {
  const known = names.filter((n) => n !== undefined)
  if (known.length === 0) return `${names.length} ${noun}${names.length === 1 ? '' : 's'}`
  return known.length > most ? `${known.slice(0, most).join(', ')} and ${names.length - most} more` : known.join(', ')
}

function conditionText(c: Condition, n: Names): string {
  switch (c.kind) {
    case 'severity':
      return andUp(c.at_least)
    case 'folder':
      return list(c.ids.map(n.folder), 'folder')
    case 'host_group':
      return list(c.ids.map(n.host_group), 'host group')
    case 'host':
      return `${c.ids.length} ${c.ids.length === 1 ? 'host' : 'hosts'}`
    case 'tag':
      return list(c.choice_ids.map((x) => n.tag(c.group_id, x)), 'tag')
    case 'service':
      return c.names.join(', ')
    case 'problem':
      return `“${c.text}”`
    case 'time_period':
      return n.time_period(c.id) ?? 'a time period'
  }
}

/** Which problems: "High and up · not Annex". */
export function aboutText(a: ActionInput, n: Names): string {
  const all = a.conditions.map((c) => (c.not ? 'not ' : '') + conditionText(c, n))
  if (all.length === 0) return 'Every problem'
  if (all.length === 1 || a.combine === 'all') return all.join(' · ')
  if (a.combine === 'any') return all.join(' or ')
  return `${all.join(' · ')} (${a.combine})`
}

const whoText = (to: Recipient[], n: Names) => list(to.map((r) => (r.kind === 'everyone' ? 'everyone' : n[r.kind](r.id))), 'recipient')

/** Who is told when: "Everyone at once, every 30 min; then ...". */
export function stepsText(a: ActionInput, n: Names): string {
  const text = [...a.steps]
    .sort((x, y) => x.after_minutes - y.after_minutes)
    .map((s) => {
      const when = s.after_minutes === 0 ? 'at once' : `after ${span(s.after_minutes)}`
      if (s.kind === 'ticket') return `a ticket ${when}`
      const again = s.repeat_minutes === null ? '' : `, every ${span(s.repeat_minutes)}${s.repeat_times === null ? '' : ` (${s.repeat_times}×)`}`
      return `${whoText(s.to, n)} ${when}${again}`
    })
    .join('; ')
  return text.charAt(0).toUpperCase() + text.slice(1)
}
