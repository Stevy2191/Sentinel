import type { Kind, Part } from './types'

export interface PartKind {
  kind: string
  name: string
  about: string
  /** Which reports have it. */
  of: Kind[]
  /** What can be set. */
  sets: Array<'most' | 'order' | 'show' | 'target' | 'text' | 'words' | 'per' | 'value' | 'entries'>
  /** It can be there more than once. */
  many?: boolean
}

/** Everything a report can be put together from. */
export const PART_KINDS: PartKind[] = [
  { kind: 'figures', name: 'Key figures', about: 'The large numbers at the top', of: ['period', 'incident'], sets: [] },
  { kind: 'summary', name: 'Summary', about: 'What happened, in a few sentences', of: ['period', 'incident'], sets: ['words'] },
  { kind: 'cause', name: 'Root cause', about: 'What was seen, and what is likely', of: ['incident'], sets: ['words'] },
  { kind: 'affected', name: 'What was affected', about: 'Sites, devices and for how long', of: ['incident'], sets: [] },
  { kind: 'chart', name: 'Chart', about: 'What went wrong, before, during and after', of: ['incident'], sets: ['value'] },
  { kind: 'timeline', name: 'Timeline', about: 'What happened when, with your notes', of: ['incident'], sets: ['entries'] },
  { kind: 'told', name: 'Who was told', about: 'When, and how', of: ['incident'], sets: [] },
  { kind: 'trend', name: 'Trend', about: 'This period beside the ones before', of: ['period'], sets: ['most'] },
  { kind: 'by_site', name: 'By site', about: 'Outage time and incidents per site', of: ['period'], sets: ['show', 'most'] },
  { kind: 'by_cause', name: 'By cause', about: 'Provider, power, cable, equipment', of: ['period'], sets: ['show', 'most'] },
  { kind: 'by_category', name: 'By kind of device', about: 'Switches, servers, internet lines', of: ['period'], sets: ['show', 'most'] },
  { kind: 'by_severity', name: 'By severity', about: 'How serious they were', of: ['period'], sets: ['show'] },
  { kind: 'incidents', name: 'List of incidents', about: 'All of them, or only the longest', of: ['period'], sets: ['order', 'most'] },
  { kind: 'availability', name: 'Availability', about: 'Per site or device, a mark for every day', of: ['period'], sets: ['target', 'per'] },
  { kind: 'often', name: 'Most frequent problems', about: 'What keeps coming back', of: ['period'], sets: ['most'] },
  { kind: 'downtimes', name: 'Planned work', about: 'Downtimes in the period', of: ['period'], sets: ['most'] },
  { kind: 'follow_ups', name: 'Follow-ups', about: 'What is still to do, by whom', of: ['period', 'incident'], sets: [] },
  { kind: 'text', name: 'Your own text', about: 'A part with words that stay the same', of: ['period', 'incident'], sets: ['text'], many: true },
]

export const partKind = (kind: string) => PART_KINDS.find((k) => k.kind === kind)

/** Puts a part in another place. */
export function movePart(parts: Part[], from: number, to: number): Part[] {
  const at = Math.max(0, Math.min(parts.length - 1, to))
  const next = parts.filter((_, n) => n !== from)
  const part = parts[from]
  if (part) next.splice(at, 0, part)
  return next
}

/** Kinds that can still be added. */
export const canAdd = (kind: Kind, parts: Part[]) => PART_KINDS.filter((k) => k.of.includes(kind) && (k.many || !parts.some((p) => p.kind === k.kind)))
