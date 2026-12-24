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
  /** On or off instead of a text. */
  check?: boolean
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
    place: { label: 'Shared space id' },
  },
  slack: { label: 'Slack', settings: [{ key: 'url', label: 'Webhook URL', secret: true, required: true, placeholder: 'https://hooks.slack.com/services/…', hint: 'From an app at api.slack.com/apps, under Incoming Webhooks.' }] },
  discord: { label: 'Discord', settings: [{ key: 'url', label: 'Webhook URL', secret: true, required: true, placeholder: 'https://discord.com/api/webhooks/…', hint: 'In the settings of the Discord channel: Integrations, Webhooks.' }] },
  ntfy: {
    label: 'ntfy',
    settings: [
      { key: 'url', label: 'Server', placeholder: 'https://ntfy.sh', hint: 'On ntfy.sh, anyone who knows a topic can read it.' },
      { key: 'token', label: 'Access token', secret: true, hint: 'Only if the server asks for one.' },
    ],
    person: { label: 'Topic' },
    place: { label: 'Shared topic' },
  },
  pushover: {
    label: 'Pushover',
    settings: [
      { key: 'token', label: 'Application token', secret: true, required: true, hint: 'From an application made at pushover.net.' },
      { key: 'emergency', label: 'A Disaster sounds until someone takes it', check: true, hint: 'Every minute for up to 50 minutes.' },
    ],
    person: { label: 'User key' },
    place: { label: 'Shared group key' },
  },
  gotify: {
    label: 'Gotify',
    settings: [
      { key: 'url', label: 'Server', required: true, placeholder: 'https://gotify.example.org' },
      { key: 'token', label: 'Application token', secret: true, required: true },
    ],
  },
  twilio: {
    label: 'Text message (Twilio)',
    settings: [
      { key: 'account', label: 'Account SID', required: true, placeholder: 'AC…' },
      { key: 'api_key', label: 'API key SID', placeholder: 'SK…', hint: 'Better than the Auth token: you can take it back.' },
      { key: 'secret', label: 'Secret of the API key', secret: true, required: true, hint: 'Without an API key, the Auth token.' },
      { key: 'from', label: 'From', required: true, placeholder: '+1 555 123 4567', hint: 'Your number, or a messaging service (MG…).' },
    ],
    person: { label: 'Phone number' },
    place: { label: 'Shared phone number' },
  },
  telnyx: {
    label: 'Text message (Telnyx)',
    settings: [
      { key: 'token', label: 'API key', secret: true, required: true },
      { key: 'from', label: 'From', required: true, placeholder: '+1 555 123 4567' },
    ],
    person: { label: 'Phone number' },
    place: { label: 'Shared phone number' },
  },
  plivo: {
    label: 'Text message (Plivo)',
    settings: [
      { key: 'account', label: 'Auth ID', required: true },
      { key: 'secret', label: 'Auth token', secret: true, required: true },
      { key: 'from', label: 'From', required: true, placeholder: '+1 555 123 4567' },
    ],
    person: { label: 'Phone number' },
    place: { label: 'Shared phone number' },
  },
  signl4: { label: 'SIGNL4', settings: [{ key: 'secret', label: 'Team secret', secret: true, required: true, hint: 'The last part of the team’s webhook address.' }] },
  pagerduty: {
    label: 'PagerDuty',
    settings: [
      { key: 'key', label: 'Integration key', secret: true, required: true, hint: 'From an Events API v2 integration of a service.' },
      { key: 'api_url', label: 'API address', placeholder: 'https://events.pagerduty.com', hint: 'Only for the EU: https://events.eu.pagerduty.com' },
    ],
  },
  apprise: {
    label: 'Apprise',
    settings: [
      { key: 'url', label: 'Apprise API server', required: true, placeholder: 'https://apprise.example.org' },
      { key: 'key', label: 'Configuration key', secret: true, required: true },
      { key: 'tag', label: 'Tag', hint: 'Only the services with this tag.' },
      { key: 'user', label: 'User name', hint: 'Only if the server asks for one.' },
      { key: 'password', label: 'Password', secret: true },
    ],
  },
  sms: {
    label: 'Text by email',
    settings: [{ key: 'gateway', label: 'Gateway', placeholder: 'sms.example.org', hint: 'The part after the @ that turns email into texts.' }],
    person: { label: 'Phone number' },
    place: { label: 'Shared phone number' },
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
  const fields = CHANNEL_KINDS[d.kind]?.settings ?? []
  const secrets = fields.filter((f) => f.secret).map((f) => f.key)
  const checks = new Set(fields.filter((f) => f.check).map((f) => f.key))
  for (const [key, value] of Object.entries(d.values)) {
    if (checks.has(key)) settings[key] = value === 'true'
    else if (value.trim()) settings[key] = value.trim()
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

/** Explains the shared address, which is easily taken for one's own. */
export function sharedHelp(kind: ChannelKind): string {
  const own = kind.person?.label ?? 'Address'
  return `Only for actions that post to this channel itself. Each person’s own ${own.charAt(0).toLowerCase()}${own.slice(1)} is set under Users and media.`
}

/** What messages go through it: people's own media, and actions that post
 * to it. */
export function usedFor(c: Channel, actions: Action[] = []): string {
  const posts = actions.filter((a) => a.steps.some((s) => s.kind === 'send' && s.to.some((r) => r.kind === 'channel' && r.id === c.id))).map((a) => a.name)
  return [...(c.personal ? ['People who chose it'] : []), ...posts].join(', ')
}
