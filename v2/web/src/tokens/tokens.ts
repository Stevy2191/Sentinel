export interface Token {
  id: number
  user_id: number
  username: string
  name: string
  /** Its first characters. */
  prefix: string
  scope: TokenScope
  created_at: string
  expires_at: string
  last_used_at: string | null
  last_used_ip: string | null
  active: boolean
}

export type TokenScope = 'read' | 'write' | 'assistant' | 'admin'

export const SCOPES: Array<{ key: TokenScope; name: string; about: string }> = [
  { key: 'read', name: 'Read', about: 'See what you can see. No changes.' },
  { key: 'write', name: 'Read and change', about: 'What you can do, except users, server settings and the audit log.' },
  { key: 'assistant', name: 'AI assistant', about: 'For Claude and other assistants. Looks, tests and proposes; changes wait for your yes.' },
  { key: 'admin', name: 'Everything', about: 'All you can do. Pick this only when a script needs it.' },
]

export const scopeName = (scope: TokenScope) => SCOPES.find((s) => s.key === scope)?.name ?? scope

const DAY = 86_400_000
const SOON = 14

/** How long a token still works, for its chip. */
export function expiry(token: Pick<Token, 'active' | 'expires_at'>, now: number): { kind: 'ok' | 'soon' | 'expired'; text: string } {
  const days = Math.floor((new Date(token.expires_at).getTime() - now) / DAY)
  if (!token.active || days < 0) return { kind: 'expired', text: 'Expired' }
  if (days > SOON) return { kind: 'ok', text: '' }
  return { kind: 'soon', text: days === 0 ? 'Within a day' : days === 1 ? 'In 1 day' : `In ${days} days` }
}
