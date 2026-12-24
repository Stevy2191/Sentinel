import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface MessageText {
  subject: string
  body: string
}

export interface Texts {
  /** What Sentinel comes with, one per event. */
  standard: Array<MessageText & { event: string; about: string }>
  /** What people wrote; `channel_id` null is for every channel without its
   * own. */
  changed: Array<MessageText & { event: string; channel_id: number | null }>
  macros: Array<{ name: string; about: string }>
}

export const useTexts = () => useQuery({ queryKey: ['alert-templates'], queryFn: ({ signal }) => api<Texts>('GET', '/alert-templates', undefined, signal) })

export const TEXT_TABS = [
  { key: 'problem', label: 'Problem', events: ['problem'] },
  { key: 'recovery', label: 'Recovery', events: ['recovery'] },
  { key: 'update', label: 'Update', events: ['repeat', 'worse', 'acknowledged', 'comment'] },
] as const
export type TextTab = (typeof TEXT_TABS)[number]['key']

/** Texts that are not saved yet, by `textKey`; null goes back to the text
 * from before. */
export type TextDrafts = Record<string, MessageText | null>

export const textKey = (event: string, channel: number | null) => `${event}/${channel ?? ''}`

const written = (t: Texts, event: string, channel: number | null) => t.changed.find((c) => c.event === event && c.channel_id === channel)

/** The text people wrote for just this, or are writing. */
export function ownText(t: Texts, drafts: TextDrafts, event: string, channel: number | null): MessageText | null {
  const draft = drafts[textKey(event, channel)]
  return draft === undefined ? (written(t, event, channel) ?? null) : draft
}

/** What is sent: a channel's own text, else the one for every channel, else
 * the standard one. */
export function textFor(t: Texts, drafts: TextDrafts, event: string, channel: number | null): MessageText {
  const own = ownText(t, drafts, event, channel) ?? (channel === null ? null : ownText(t, drafts, event, null))
  const { subject, body } = own ?? t.standard.find((s) => s.event === event) ?? { subject: '', body: '' }
  return { subject, body }
}

/** Drafts that would change something. */
export function changes(t: Texts | undefined, drafts: TextDrafts) {
  if (!t) return []
  return Object.entries(drafts).flatMap(([key, text]) => {
    const [event = '', id] = key.split('/')
    const channel = id ? Number(id) : null
    const now = written(t, event, channel)
    const same = text === null ? !now : now ? now.subject === text.subject && now.body === text.body : false
    return same ? [] : [{ key, event, channel, text }]
  })
}

export function saveText({ event, channel, text }: { event: string; channel: number | null; text: MessageText | null }) {
  if (text) return api('PUT', `/alert-templates/${event}`, { channel_id: channel, ...text })
  return api('DELETE', `/alert-templates/${event}${channel === null ? '' : `?channel_id=${channel}`}`)
}
