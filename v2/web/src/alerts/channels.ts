import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Action } from './actions'
import type { Channel } from './media'

type Settings = Record<string, unknown>

/** A channel with its settings. */
export interface ChannelDetail {
  id: number
  kind: string
  /** It cannot be deleted; its settings are the mail settings. */
  built_in: boolean
  name: string
  enabled: boolean
  /** Where messages to the channel itself go. */
  address: string | null
  settings: Settings
  /** Secrets that are set, by name. */
  secrets_set: string[]
  header_names: string[]
  /** The server that Teams and webhook messages go to. */
  server: string | null
  not_ready: string | null
  last_error: string | null
}

export const useChannel = (id: number | undefined) => useQuery({ queryKey: ['alert-channels', id], enabled: id !== undefined, queryFn: ({ signal }) => api<ChannelDetail>('GET', `/alert-channels/${id}`, undefined, signal) })

export interface SettingField {
  key: string
  label: string
  /** Never shown again once saved. */
  secret?: boolean
  required?: boolean
  placeholder?: string
  hint?: string
}

export interface AddressField {
  label: string
  placeholder?: string
}

export interface ChannelKind {
  label: string
  settings: SettingField[]
  /** What people enter to be reached here. */
  person?: AddressField
  /** What the channel itself can post to. */
  place?: AddressField
}

/** What each kind of channel asks for. A webhook's method, headers and JSON
 * have fields of their own. */
export const CHANNEL_KINDS: Record<string, ChannelKind> = {
  email: { label: 'Email', settings: [], person: { label: 'Email address' } },
  teams: { label: 'Microsoft Teams', settings: [{ key: 'url', label: 'Workflow webhook URL', secret: true, required: true, placeholder: 'https://…', hint: 'In Teams: the menu of the channel, Workflows, “when a webhook request is received”.' }] },
  webex: {
    label: 'Webex',
    settings: [
      { key: 'token', label: 'Bot access token', secret: true, required: true, hint: 'From a bot made at developer.webex.com.' },
      { key: 'api_url', label: 'API address', placeholder: 'https://webexapis.com/v1', hint: 'Only for Webex for Government.' },
    ],
    person: { label: 'Email address in Webex' },
    place: { label: 'Space id' },
  },
  ntfy: {
    label: 'ntfy',
    settings: [
      { key: 'url', label: 'Server', placeholder: 'https://ntfy.sh', hint: 'On ntfy.sh, anyone who knows a topic can read it.' },
      { key: 'token', label: 'Access token', secret: true, hint: 'Only if the server asks for one.' },
    ],
    person: { label: 'Topic' },
    place: { label: 'Topic' },
  },
  sms: {
    label: 'Text by email',
    settings: [{ key: 'gateway', label: 'Gateway', placeholder: 'sms.example.org', hint: 'The part after the @ that turns email into texts.' }],
    person: { label: 'Phone number' },
    place: { label: 'Phone number' },
  },
  webhook: { label: 'Webhook', settings: [{ key: 'url', label: 'URL', secret: true, required: true, placeholder: 'https://…' }] },
}

/** The JSON a webhook sends when nobody wrote another. */
export const WEBHOOK_JSON = `{
  "event": "{EVENT.KIND}",
  "severity": "{EVENT.SEVERITY}",
  "subject": "{ALERT.SUBJECT}",
  "message": "{ALERT.MESSAGE}",
  "url": "{EVENT.URL}"
}`

export interface HeaderDraft {
  key: number
  name: string
  value: string
  /** It has a saved value, which stays when `value` is empty. */
  saved: boolean
}

export interface ChannelDraft {
  kind: string
  name: string
  enabled: boolean
  address: string
  /** By setting; a secret is empty until someone types a new one. */
  values: Record<string, string>
  /** Saved secrets to forget. */
  forget: string[]
  headers: HeaderDraft[]
}

export function channelDraft(kind: string, c?: ChannelDetail): ChannelDraft {
  const text = Object.entries(c?.settings ?? {}).map(([k, v]) => [k, typeof v === 'string' ? v : JSON.stringify(v)] as const)
  return {
    kind,
    name: c?.name ?? CHANNEL_KINDS[kind]?.label ?? '',
    enabled: c?.enabled ?? true,
    address: c?.address ?? '',
    values: Object.fromEntries(text),
    forget: [],
    headers: (c?.header_names ?? []).map((name, key) => ({ key, name, value: '', saved: true })),
  }
}

/** What the API takes. A secret that is left out stays as it is. */
export function channelInput(d: ChannelDraft) {
  const settings: Settings = {}
  const secrets = CHANNEL_KINDS[d.kind]?.settings.filter((f) => f.secret).map((f) => f.key) ?? []
  for (const [key, value] of Object.entries(d.values)) {
    if (value.trim()) settings[key] = value.trim()
  }
  for (const key of secrets) {
    if (!settings[key] && d.forget.includes(key)) settings[key] = ''
  }
  if (d.kind === 'webhook') settings.headers = d.headers.filter((h) => h.name.trim()).map((h) => ({ name: h.name.trim(), ...(h.value || !h.saved ? { value: h.value } : {}) }))
  return { kind: d.kind, name: d.name.trim(), enabled: d.enabled, address: d.address.trim() || null, settings }
}

export interface ChannelState {
  kind: 'plain' | 'ok' | 'warn'
  icon: string
  word: string
}

/** How a channel does, in a word. */
export function channelState(c: Channel): ChannelState {
  if (!c.enabled) return { kind: 'plain', icon: '–', word: 'off' }
  if (c.not_ready) return { kind: 'warn', icon: '▲', word: 'not set up' }
  if (c.failed > 0) return { kind: 'warn', icon: '▲', word: `${c.failed} ${c.failed === 1 ? 'failure' : 'failures'}` }
  return { kind: 'ok', icon: '✓', word: 'ok' }
}

/** What messages go through it: people's own media, and actions that post
 * to it. */
export function usedFor(c: Channel, actions: Action[] = []): string {
  const posts = actions.filter((a) => a.steps.some((s) => s.to.some((r) => r.kind === 'channel' && r.id === c.id))).map((a) => a.name)
  return [...(c.personal ? ['People who chose it'] : []), ...posts].join(', ')
}
