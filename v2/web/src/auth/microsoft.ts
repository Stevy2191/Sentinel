import { api } from '../api/client'
import type { SecondSteps } from '../api/types'

export type SignInAnswer = { next: 'mfa' | 'mfa_setup' | 'done'; second_steps: SecondSteps }

export interface MicrosoftTest {
  username: string
  name: string
  email: string | null
  groups: string[]
  too_many_groups: boolean
  matched: string[]
  second_step: boolean
  /** Microsoft said who they are in Active Directory; null while that is off. */
  windows_known: boolean | null
}

export type MicrosoftResult = { result: 'signed_in' } | ({ result: 'second_step' } & SignInAnswer) | ({ result: 'test' } & MicrosoftTest)

const NEXT = 'sentinel.after-microsoft'

/** Goes to Microsoft. `next` is where to go once signed in. */
export async function goToMicrosoft(why: 'sign-in' | 'test', next: string | null = null): Promise<void> {
  const { url } = await api<{ url: string }>('POST', `/auth/microsoft/${why}`)
  if (next === null) sessionStorage.removeItem(NEXT)
  else sessionStorage.setItem(NEXT, next)
  window.location.assign(url)
}

/** Where to go after coming back, as asked before leaving. */
export function takeNext(): string | null {
  const next = sessionStorage.getItem(NEXT)
  sessionStorage.removeItem(NEXT)
  return next
}

/** What the server needs from the address Microsoft sent us back to. */
export function finishBody(search: string): Record<string, string> | null {
  const q = new URLSearchParams(search)
  const state = q.get('state')
  if (!state) return null
  const body: Record<string, string> = { state }
  for (const key of ['code', 'error', 'error_description']) {
    const value = q.get(key)
    if (value) body[key] = value
  }
  return body
}
