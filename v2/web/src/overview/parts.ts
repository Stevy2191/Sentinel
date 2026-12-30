import type { HostTotals, ServiceTotals } from './figures'

export type PartTone = 'ok' | 'warn' | 'crit' | 'unkn' | 'brand' | 'muted'

/** So many hosts or services that are the same way. */
export interface Part {
  n: number | undefined
  word: string
  icon: string
  tone: PartTone
  to: string
}

export const TEXT: Record<PartTone, string> = { ok: 'text-ok', warn: 'text-warn', crit: 'text-crit', unkn: 'text-unkn', brand: 'text-brand', muted: 'text-muted' }
export const BAR: Record<PartTone, string> = { ok: 'bg-ok', warn: 'bg-warn', crit: 'bg-crit', unkn: 'bg-unkn', brand: 'bg-brand', muted: 'bg-muted/50' }

const off = (n: number | undefined, word: string, icon: string, to: string): Part => ({ n, word, icon, tone: 'muted', to })

/** Hosts by how they are, the good ones first. Each is counted once. `at` is
 * added to the links: `&folder_id=4`. */
export const hostParts = (h: HostTotals, at = ''): Part[] => [
  // A website or domain name without a host check is up when its services are OK.
  { n: (h.up ?? 0) + (h.ok ?? 0), word: 'up', icon: '✓', tone: 'ok', to: `/hosts?state=up${h.ok ? ',none' : ''}${at}` },
  { n: h.down, word: 'down', icon: '▼', tone: 'crit', to: `/hosts?state=down${at}` },
  { n: h.trouble, word: 'in trouble', icon: '▲', tone: 'warn', to: `/hosts?state=none${at}` },
  { n: h.unreachable, word: 'unreachable', icon: '?', tone: 'unkn', to: `/hosts?state=unreachable${at}` },
  { n: h.downtime, word: 'in downtime', icon: '◷', tone: 'brand', to: '/downtimes' },
  off(h.affected, 'affected', '?', `/hosts?state=unreachable${at}`),
  off(h.pending, 'pending', '…', `/hosts?state=pending,none${at}`),
  off(h.none, 'not checked', '–', `/hosts?state=none${at}`),
  off(h.paused, 'paused', '⏸', `/hosts?state=paused${at}`),
  off(h.disabled, 'disabled', '⊘', `/hosts?state=disabled${at}`),
]

/** The same for services. */
export const serviceParts = (s: ServiceTotals, at = ''): Part[] => [
  { n: s.ok, word: 'OK', icon: '✓', tone: 'ok', to: `/services?state=ok${at}` },
  { n: s.critical, word: 'critical', icon: '✕', tone: 'crit', to: `/services?state=critical${at}` },
  { n: s.warning, word: 'warning', icon: '▲', tone: 'warn', to: `/services?state=warning${at}` },
  { n: s.unknown, word: 'unknown', icon: '?', tone: 'unkn', to: `/services?state=unknown${at}` },
  { n: s.downtime, word: 'in downtime', icon: '◷', tone: 'brand', to: '/downtimes' },
  off(s.affected, 'affected', '?', `/services?state=critical,warning,unknown${at}`),
  off(s.pending, 'pending', '…', `/services?state=pending${at}`),
  off(s.paused, 'paused', '⏸', `/services?state=paused${at}`),
  off(s.disabled, 'disabled', '⊘', `/services?state=disabled${at}`),
]

/** Outside services. */
export const outsideParts = (o: HostTotals): Part[] => [
  { n: (o.up ?? 0) + (o.ok ?? 0), word: 'OK', icon: '✓', tone: 'ok', to: '/outside' },
  { n: (o.trouble ?? 0) + (o.down ?? 0) + (o.unreachable ?? 0), word: 'in trouble', icon: '▲', tone: 'warn', to: '/outside' },
  { n: (o.downtime ?? 0) + (o.affected ?? 0), word: 'in downtime', icon: '◷', tone: 'brand', to: '/downtimes' },
  off((o.pending ?? 0) + (o.none ?? 0), 'not known yet', '…', '/outside'),
  off((o.paused ?? 0) + (o.disabled ?? 0), 'off', '⏸', '/outside'),
]
