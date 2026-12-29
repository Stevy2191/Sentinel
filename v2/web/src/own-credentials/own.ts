import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { LastUse } from '../credentials/credentials'

/** An SSH sign-in of one's own. Nobody else gets to see it. */
export interface OwnCredential {
  id: number
  name: string
  user: string
  sign_in: 'password' | 'key'
  public_key: string | null
  /** Which secrets are saved. They are never sent. */
  secrets_set: string[]
  last_used: LastUse | null
}

export interface OwnDraft {
  name: string
  user: string
  by: 'password' | 'key'
  enable: boolean
  password: string
  private_key: string
  enable_password: string
}

export const ownDraft = (c?: OwnCredential): OwnDraft => ({
  name: c?.name ?? '',
  user: c?.user ?? '',
  by: c?.sign_in ?? 'password',
  enable: c?.secrets_set.includes('enable_password') ?? false,
  password: '',
  private_key: '',
  enable_password: '',
})

/** A secret that is left empty stays as it is. */
export const ownInput = (d: OwnDraft) => ({
  name: d.name.trim(),
  user: d.user.trim(),
  sign_in: d.by,
  enable: d.enable,
  ...(d.by === 'password' && d.password && { password: d.password }),
  ...(d.by === 'key' && d.private_key && { private_key: d.private_key }),
  ...(d.enable && d.enable_password && { enable_password: d.enable_password }),
})

export const useOwnCredentials = () => useQuery({ queryKey: ['own-credentials'], queryFn: ({ signal }) => api<OwnCredential[]>('GET', '/own-credentials', undefined, signal), staleTime: 60_000 })

/** In "Sign in as": the shared one. */
export const SHARED = 'shared'

/** Which of their own a person signs in with; undefined is the shared one.
 * That is what is used unless they choose, or there is none. `before`: the
 * run that is asked for again used one of their own. */
export function signInFor(chosen: string, own: OwnCredential[], shared: boolean, before = false): number | undefined {
  if (chosen === SHARED && shared) return undefined
  const picked = own.find((c) => String(c.id) === chosen)
  if (picked) return picked.id
  return before || !shared ? own[0]?.id : undefined
}

export const signInOptions = (own: OwnCredential[], shared: boolean) => [...own.map((c) => ({ value: String(c.id), label: `${c.name} (yours)` })), ...(shared ? [{ value: SHARED, label: 'The shared one' }] : [])]
