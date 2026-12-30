// How each state looks and what it is called. Status is never color alone:
// every state has its own icon and word.

import type { ServiceCounts } from './types'

export type Tone = 'ok' | 'warn' | 'crit' | 'unkn' | 'muted'

export interface StateLook {
  icon: string
  /** In the badge. */
  word: string
  /** In filters and for screen readers. */
  name: string
  tone: Tone
}

export const HOST_STATES = {
  down: { icon: '▼', word: 'Down', name: 'Down', tone: 'crit' },
  unreachable: { icon: '?', word: 'Unreachable', name: 'Unreachable', tone: 'unkn' },
  pending: { icon: '…', word: 'Pending', name: 'Pending: not checked yet', tone: 'muted' },
  up: { icon: '✓', word: 'Up', name: 'Up', tone: 'ok' },
  none: { icon: '–', word: 'No check', name: 'No host check', tone: 'muted' },
  paused: { icon: '⏸', word: 'Paused', name: 'Paused', tone: 'muted' },
  disabled: { icon: '⊘', word: 'Disabled', name: 'Disabled', tone: 'muted' },
} satisfies Record<string, StateLook>

export const SERVICE_STATES = {
  critical: { icon: '✕', word: 'Critical', name: 'Critical', tone: 'crit' },
  warning: { icon: '▲', word: 'Warning', name: 'Warning', tone: 'warn' },
  unknown: { icon: '?', word: 'Unknown', name: 'Unknown', tone: 'unkn' },
  pending: { icon: '…', word: 'Pending', name: 'Pending: not checked yet', tone: 'muted' },
  ok: { icon: '✓', word: 'OK', name: 'OK', tone: 'ok' },
  paused: { icon: '⏸', word: 'Paused', name: 'Paused', tone: 'muted' },
  disabled: { icon: '⊘', word: 'Disabled', name: 'Disabled', tone: 'muted' },
} satisfies Record<string, StateLook>

export type HostState = keyof typeof HOST_STATES
export type ServiceState = keyof typeof SERVICE_STATES

/** A host that is up but has services in trouble is not simply green. One
 * without a check of its own, such as a domain name, is as its services are. */
export function hostLook(state: HostState, services?: ServiceCounts): StateLook {
  if (state === 'none' && services && services.total > 0) {
    const worst = (['critical', 'warning', 'unknown', 'pending'] as const).find((s) => services[s] > 0) ?? 'ok'
    const look = SERVICE_STATES[worst]
    return { ...look, name: `${look.name} (its services; it has no host check)` }
  }
  if (state !== 'up' || !services) return HOST_STATES[state]
  const worst = (['critical', 'warning', 'unknown'] as const).find((s) => services[s] > 0)
  if (!worst) return HOST_STATES.up
  const { name, tone } = SERVICE_STATES[worst]
  return { icon: worst === 'unknown' ? '?' : '▲', word: 'Up', name: `Up, with services that are ${name.toLowerCase()}`, tone }
}

/** Good and quiet states are plain words; only trouble gets a filled badge. */
export const TONES: Record<Tone, string> = {
  ok: 'quiet text-ok',
  warn: 'bg-warn/15 text-warn',
  crit: 'bg-crit/20 text-crit',
  unkn: 'bg-unkn/20 text-unkn',
  muted: 'quiet text-muted',
}
