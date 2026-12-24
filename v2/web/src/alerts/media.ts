import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { SEVERITIES } from '../host/triggers'
import type { Severity } from '../host/host'

/** One way a person is reached. */
export interface Media {
  id: number
  channel_id: number
  channel: string
  channel_kind: string
  /** Null: the address of the account. */
  address: string | null
  /** Null: the account has none. */
  send_to: string | null
  min_severity: Severity
  time_period_id: number
  time_period: string
  enabled: boolean
}

export interface Channel {
  id: number
  kind: string
  name: string
  enabled: boolean
  /** What keeps it from working. */
  not_ready: string | null
  /** People can add it to how they are reached. */
  personal: boolean
  /** An action can post to the channel itself. */
  shared: boolean
  /** Messages in the past 7 days. */
  sent: number
  failed: number
}

/** Your own media, or someone else's. */
export const mediaPath = (user?: number): string => (user === undefined ? '/media' : `/users/${user}/media`)

export const useMedia = (user?: number) => useQuery({ queryKey: ['media', user ?? 'mine'], queryFn: ({ signal }) => api<Media[]>('GET', mediaPath(user), undefined, signal) })

export const useChannels = (enabled = true) => useQuery({ queryKey: ['alert-channels'], enabled, queryFn: ({ signal }) => api<Channel[]>('GET', '/alert-channels', undefined, signal), refetchInterval: 30_000 })

/** "High and up". */
export function andUp(severity: Severity): string {
  const label = SEVERITIES.find((s) => s.value === severity)?.label ?? severity
  if (severity === SEVERITIES[0]?.value) return 'All'
  return severity === SEVERITIES.at(-1)?.value ? `${label} only` : `${label} and up`
}

/** Why nothing gets there, if so. */
export function blocked(m: Media, channels: Channel[] = []): string | null {
  if (!m.send_to) return 'The account has no address.'
  const c = channels.find((x) => x.id === m.channel_id)
  if (c && !c.enabled) return `${c.name} is turned off.`
  return c?.not_ready ?? null
}

/** A message in the delivery log. */
export interface Delivery {
  id: number
  at: string
  kind: 'problem' | 'repeat' | 'recovery' | 'update' | 'test'
  /** Null once it is deleted. */
  problem_id: number | null
  problem: string
  host: string
  action: string
  step: number | null
  recipient: string
  channel: string
  address: string
  subject: string
  state: 'queued' | 'sending' | 'sent' | 'failed' | 'canceled'
  attempts: number
  answer: string | null
}

/** What came of a message that was just sent; waits until it is known. */
export const useOutcome = (id: number | null) =>
  useQuery({
    queryKey: ['delivery-log', 'outcome', id],
    enabled: id !== null,
    queryFn: async ({ signal }) => (await api<DeliveryPage>('GET', '/delivery-log?limit=20', undefined, signal)).items.find((d) => d.id === id) ?? null,
    refetchInterval: (q) => (q.state.data?.state === 'sent' || q.state.data?.state === 'failed' ? false : 1_000),
  })

export interface DeliveryPage {
  items: Delivery[]
  total: number
}

/** What a message was for, when it is not the first about its problem. */
export const KINDS: Record<Delivery['kind'], string> = { problem: '', repeat: 'Still open', recovery: 'Resolved', update: 'Update', test: 'Test message' }

export const OUTCOMES: Record<Delivery['state'], { word: string; icon: string; kind: 'plain' | 'ok' | 'crit' }> = {
  queued: { word: 'Waiting', icon: '○', kind: 'plain' },
  sending: { word: 'Sending', icon: '○', kind: 'plain' },
  sent: { word: 'Sent', icon: '✓', kind: 'ok' },
  failed: { word: 'Failed', icon: '✕', kind: 'crit' },
  canceled: { word: 'Not needed any more', icon: '–', kind: 'plain' },
}
