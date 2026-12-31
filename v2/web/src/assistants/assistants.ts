import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

/** An assistant: nobody's account, with a key of its own. */
export interface Assistant {
  id: number
  name: string
  /** False: shut out. */
  enabled: boolean
  /** Else it only looks. */
  may_propose: boolean
  created_at: string
  last_seen_at: string | null
  last_seen_ip: string | null
  /** Such as Claude on the web: it has no key. */
  signs_in: boolean
}

/** `GET /assistants`. */
export interface Assistants {
  enabled: boolean
  /** Null until Sentinel knows its own address. */
  address: string | null
  /** The same for apps on the internet. */
  internet_address: string | null
  waiting: number
  assistants: Assistant[]
}

export interface ProposalField {
  field: string
  /** Missing where Sentinel does not know. */
  before?: unknown
  after: unknown
}

export interface ProposalStep {
  /** In Sentinel's words. */
  does: string
  /** Such as `PUT /hosts/12`. */
  request: string
  about: Array<{ kind: string; id: string; name: string }>
  fields: ProposalField[]
  /** What the request could not keep. */
  left_out: ProposalField[]
  /** Links between hosts, such as `ups-01 behind core-sw-01`. */
  takes_away: string[]
}

export interface StepOutcome {
  request: string
  ok: boolean
  /** It waits under Review changes. */
  held: boolean
  id?: unknown
  message?: string
  /** What it found out, for the assistant. */
  result?: unknown
}

export interface Proposal {
  id: number
  app: string
  /** This and `why` are the assistant's words. */
  title: string
  why: string
  state: 'waiting' | 'running' | 'done' | 'failed' | 'rejected' | 'expired'
  created_at: string
  expires_at: string
  decided_at: string | null
  steps: ProposalStep[]
  outcome: StepOutcome[]
  answer: string | null
}

export interface Activity {
  seq: number
  at: string
  action: string
  outcome: 'success' | 'failure' | 'denied'
  app: string
  /** The assistant, or the person who decided. */
  by: string
  about: string
}

const KEY = ['assistants']
export const ASSISTANTS_KEY = KEY
const often = { refetchInterval: 10_000 }

export const MAY = [
  { value: 'look', label: 'Only look' },
  { value: 'propose', label: 'Look, test and propose' },
]

export const useAssistants = (every = often.refetchInterval) => useQuery({ queryKey: [...KEY, 'state'], queryFn: ({ signal }) => api<Assistants>('GET', '/assistants', undefined, signal), refetchInterval: every })
export const useProposals = () => useQuery({ queryKey: [...KEY, 'proposals'], queryFn: ({ signal }) => api<Proposal[]>('GET', '/assistants/proposals?waiting=true', undefined, signal), ...often })
export const useActivity = () => useQuery({ queryKey: [...KEY, 'activity'], queryFn: ({ signal }) => api<Activity[]>('GET', '/assistants/activity', undefined, signal), ...often })

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v)

/** `snmp_port` as a person reads it. */
const words = (field: string) => (field === 'params' ? '' : field.replaceAll('_', ' '))

/** One line for each value that a step sets; what is inside an object that
 * stays the same is left out. */
export function fieldLines(fields: ProposalField[]): ProposalField[] {
  return fields.flatMap(({ field, before, after }) => {
    if (!isObject(after) || Object.keys(after).length === 0 || (before !== undefined && before !== null && !isObject(before))) return [{ field: words(field), before, after }]
    const was: Record<string, unknown> = isObject(before) ? before : {}
    const keys = [...new Set([...Object.keys(was), ...Object.keys(after)])]
    return keys
      .filter((k) => JSON.stringify(was[k]) !== JSON.stringify(after[k]))
      .map((k) => ({ field: [words(field), words(k)].filter(Boolean).join(' › '), before: isObject(before) ? (was[k] ?? null) : undefined, after: after[k] ?? null }))
  })
}

/** A value in a few words. */
export function valueText(v: unknown): string {
  if (v === null || v === undefined || v === '') return 'nothing'
  if (typeof v === 'boolean') return v ? 'yes' : 'no'
  if (typeof v === 'string') {
    const made = /^\{step(\d+)\.[a-z_.]+\}$/.exec(v)
    return made ? `what step ${made[1]} makes` : v
  }
  if (Array.isArray(v) && v.every((x) => !isObject(x) && !Array.isArray(x))) return v.length === 0 ? 'nothing' : v.map(valueText).join(', ')
  return JSON.stringify(v)
}

const DONE: Record<string, string> = {
  'assistant.read': 'Looked',
  'assistant.test': 'Tested',
  'assistant.propose': 'Proposed',
  'assistant.withdraw': 'Took back',
  'assistant.approve': 'said yes',
  'assistant.reject': 'said no',
  'assistant.refused': 'Refused',
}

export function activityText(a: Pick<Activity, 'action' | 'outcome' | 'by'>): string {
  const word = DONE[a.action] ?? a.action
  const done = word.startsWith('said') ? `${a.by} ${word}` : word
  return a.outcome === 'success' || a.action === 'assistant.refused' ? done : `${done}, ${a.outcome === 'denied' ? 'refused' : 'failed'}`
}

export type ConnectApp = 'claude-code' | 'lm-studio' | 'open-webui' | 'other'

/** Apps that sign in, and get no key. */
export type SignInApp = 'claude' | 'chatgpt'

export const SIGN_IN_APPS: Array<{ value: SignInApp; label: string; steps: string }> = [
  { value: 'claude', label: 'Claude (app, website, phone)', steps: 'In Claude: Customize > Connectors > Add custom connector. Paste this address, choose Add, then Connect.' },
  { value: 'chatgpt', label: 'ChatGPT', steps: 'In ChatGPT, add a connector of your own with this address, and sign in with OAuth.' },
]

/** Apps that take a key. */
export const CONNECT_APPS: Array<{ value: ConnectApp; label: string }> = [
  { value: 'claude-code', label: 'Claude Code' },
  { value: 'lm-studio', label: 'LM Studio (local models)' },
  { value: 'open-webui', label: 'Open WebUI (local models, Ollama)' },
  { value: 'other', label: 'Another app' },
]

/** What to copy into an app, and where it goes. */
export function howToConnect(app: ConnectApp, address: string, key: string): { label: string; text: string; steps: string } {
  switch (app) {
    case 'claude-code':
      return {
        label: 'Command',
        text: `claude mcp add --transport http sentinel ${address} --header "Authorization: Bearer ${key}"`,
        steps: 'Run this on your computer.',
      }
    case 'lm-studio':
      return {
        label: 'mcp.json',
        text: JSON.stringify({ mcpServers: { sentinel: { url: address, headers: { Authorization: `Bearer ${key}` } } } }, null, 2),
        steps: 'In LM Studio: Program > Install > Edit mcp.json. If other servers are in it, add only the "sentinel" part.',
      }
    case 'open-webui':
      return {
        label: 'Key',
        text: key,
        steps: `In Open WebUI: Settings > Integrations > Connectors > + > MCP. URL: ${address}. Auth: Bearer, with this key.`,
      }
    case 'other':
      return { label: 'Header', text: `Authorization: Bearer ${key}`, steps: `The app needs this header and the address ${address} (MCP, streamable HTTP).` }
  }
}
