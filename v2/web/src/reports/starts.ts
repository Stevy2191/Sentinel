import type { Look, Part, Setup } from './types'

const part = (n: number, kind: string, title: string, more: Partial<Part> = {}): Part => ({ id: `p${n}`, kind, title, on: true, ...more })

interface Start {
  key: string
  name: string
  about: string
  setup: Pick<Setup, 'name' | 'period' | 'parts'> & { every: Setup['schedule']['every']; severity?: string }
}

/** What a new report can start from; all of it can be changed. */
export const STARTS: Start[] = [
  {
    key: 'month',
    name: 'Monthly incident summary',
    about: 'For leadership: totals, causes, sites, the longest outages, what is still to do',
    setup: {
      name: 'Monthly incident summary',
      period: { last: 'month' },
      every: 'month',
      parts: [
        part(1, 'figures', ''),
        part(2, 'summary', 'Summary'),
        part(3, 'trend', 'Incidents by month', { most: 6 }),
        part(4, 'by_site', 'Outage time by site', { show: 'bars' }),
        part(5, 'by_cause', 'Causes', { show: 'bars' }),
        part(6, 'incidents', 'Longest incidents', { order: 'longest', most: 5 }),
        part(7, 'availability', 'Availability by site', { target: 99.9 }),
        part(8, 'follow_ups', 'Open follow-ups'),
      ],
    },
  },
  {
    key: 'quarter',
    name: 'Quarterly review',
    about: 'The quarter against the one before, with trends and what keeps coming back',
    setup: {
      name: 'Quarterly review',
      period: { last: 'quarter' },
      every: 'quarter',
      parts: [
        part(1, 'figures', ''),
        part(2, 'summary', 'Summary'),
        part(3, 'trend', 'Incidents by quarter', { most: 6 }),
        part(4, 'by_site', 'By site', { show: 'table' }),
        part(5, 'by_category', 'By kind of device', { show: 'bars' }),
        part(6, 'by_cause', 'Causes', { show: 'bars' }),
        part(7, 'often', 'Most frequent problems', { most: 10 }),
        part(8, 'availability', 'Availability by site', { target: 99.9 }),
        part(9, 'follow_ups', 'Open follow-ups'),
      ],
    },
  },
  {
    key: 'week',
    name: 'Weekly recap for the team',
    about: 'Every incident of last week, and planned work',
    setup: {
      name: 'Weekly recap',
      period: { last: 'week' },
      every: 'week',
      severity: 'average',
      parts: [part(1, 'figures', ''), part(2, 'incidents', 'Incidents', { order: 'time' }), part(3, 'often', 'Most frequent problems', { most: 5 }), part(4, 'downtimes', 'Planned work'), part(5, 'follow_ups', 'Open follow-ups')],
    },
  },
  { key: 'blank', name: 'From scratch', about: 'Only the key figures; add what you need', setup: { name: '', period: { last: 'month' }, every: 'month', parts: [part(1, 'figures', '')] } },
]

/** A new report that starts from one of `STARTS`. */
export function startOf(key: string | null, zone: string, look: Look): Setup {
  const { setup } = STARTS.find((s) => s.key === key) ?? (STARTS[0] as Start)
  return {
    name: setup.name,
    kind: 'period',
    title: '',
    period: setup.period,
    compare: true,
    covers: { folders: [], groups: [], tags: [], severity: setup.severity ?? 'high', only_down: false, outside: false, downtime: false, minutes: 0 },
    parts: setup.parts,
    look,
    schedule: { on: false, every: setup.every, weekday: 'mon', day: 1, time: '07:00', zone },
    users: [],
    emails: [],
    formats: ['pdf'],
    review: false,
  }
}
