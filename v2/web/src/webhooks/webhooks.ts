import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { ChannelState, HeaderDraft } from '../alerts/channels'

/** Something outside that is told what happens, as JSON. */
export interface Webhook {
  id: number
  name: string
  enabled: boolean
  /** The server of its address; the rest is secret. */
  server: string | null
  header_names: string[]
  events: string[]
  min_severity: string
  /** It did not answer; the next try is then. */
  paused_until: string | null
  not_ready: string | null
  last_error: string | null
}

export interface WebhookKey {
  webhook: Webhook
  key: string
}

export interface WebhookDelivery {
  id: number
  at: string
  /** `test` for a test. */
  event: string
  problem_id: number | null
  state: 'queued' | 'sending' | 'sent' | 'failed' | 'canceled'
  attempts: number
  status: number | null
  answer: string | null
  next_try: string | null
  /** What was sent; nothing before the first try. */
  body: unknown
}

export const useWebhooks = () => useQuery({ queryKey: ['webhooks'], queryFn: ({ signal }) => api<Webhook[]>('GET', '/webhooks', undefined, signal), refetchInterval: 30_000 })

export const EVENT_GROUPS = [
  {
    name: 'Problems',
    events: [
      ['problem.opened', 'Begins'],
      ['problem.closed', 'Is over'],
      ['problem.severity', 'Gets more or less severe'],
      ['problem.acknowledged', 'Acknowledged'],
      ['problem.unacknowledged', 'Acknowledgement taken back'],
      ['problem.comment', 'Comment'],
      ['problem.suppressed', 'Suppressed'],
      ['problem.unsuppressed', 'No longer suppressed'],
      ['problem.ticket', 'Gets a ticket'],
    ],
  },
  {
    name: 'Configuration',
    events: [
      ['change.created', 'Something is added'],
      ['change.updated', 'Something is changed'],
      ['change.deleted', 'Something is deleted'],
    ],
  },
] as const satisfies ReadonlyArray<{ name: string; events: ReadonlyArray<readonly [string, string]> }>

export interface WebhookDraft {
  name: string
  enabled: boolean
  /** Empty: the saved one stays. */
  url: string
  events: string[]
  min_severity: string
  headers: HeaderDraft[]
}

export function webhookDraft(w?: Webhook): WebhookDraft {
  return {
    name: w?.name ?? '',
    enabled: w?.enabled ?? true,
    url: '',
    events: w?.events ?? ['problem.opened', 'problem.closed'],
    min_severity: w?.min_severity ?? 'information',
    headers: (w?.header_names ?? []).map((name, key) => ({ key, name, value: '', saved: true })),
  }
}

/** What the API takes. A secret that is left out stays as it is. */
export function webhookInput(d: WebhookDraft) {
  return {
    name: d.name.trim(),
    enabled: d.enabled,
    ...(d.url.trim() ? { url: d.url.trim() } : {}),
    events: EVENT_GROUPS.flatMap((g) => g.events.map(([key]): string => key)).filter((e) => d.events.includes(e)),
    min_severity: d.min_severity,
    headers: d.headers.filter((h) => h.name.trim()).map((h) => ({ name: h.name.trim(), ...(h.value || !h.saved ? { value: h.value } : {}) })),
  }
}

/** How a webhook does, in a word. */
export function webhookState(w: Webhook): ChannelState {
  if (!w.enabled) return { kind: 'plain', icon: '–', word: 'off' }
  if (w.not_ready) return { kind: 'warn', icon: '▲', word: 'not set up' }
  if (w.paused_until) return { kind: 'warn', icon: '▲', word: 'no answer' }
  if (w.last_error) return { kind: 'warn', icon: '▲', word: 'failing' }
  return { kind: 'ok', icon: '✓', word: 'ok' }
}

/** Which events, in a few words. */
export function eventsText(events: string[]): string {
  return EVENT_GROUPS.map((g) => ({ name: g.name, all: g.events.length, n: g.events.filter(([e]) => events.includes(e)).length }))
    .filter((g) => g.n > 0)
    .map((g) => (g.n === g.all ? g.name : `${g.name} (${g.n} of ${g.all})`))
    .join(', ')
}
