import { describe, expect, it } from 'vitest'
import { ownDraft, ownInput, SHARED, signInFor, signInOptions, type OwnCredential } from './own'

const one = (id: number, name: string): OwnCredential => ({ id, name, user: 'ann', sign_in: 'password', public_key: null, secrets_set: ['password'], last_used: null })
const own = [one(4, 'Lab'), one(7, 'RADIUS')]

describe('Sign in as', () => {
  it('is the shared one until somebody chooses', () => {
    expect(signInFor('', own, true)).toBeUndefined()
    expect(signInFor(SHARED, own, true)).toBeUndefined()
    expect(signInFor('7', own, true)).toBe(7)
  })
  it('is one of their own where nothing is shared', () => {
    expect(signInFor('', own, false)).toBe(4)
    expect(signInFor(SHARED, own, false)).toBe(4)
    expect(signInFor('', [], false)).toBeUndefined()
  })
  it('is their own again after a run with one', () => {
    expect(signInFor('', own, true, true)).toBe(4)
    expect(signInFor('7', own, true, true)).toBe(7)
    expect(signInFor(SHARED, own, true, true)).toBeUndefined()
  })
  it('forgets one that was deleted', () => expect(signInFor('9', own, true)).toBeUndefined())
  it('offers the shared one only where there is one', () => {
    expect(signInOptions(own, true).map((o) => o.label)).toEqual(['Lab (yours)', 'RADIUS (yours)', 'The shared one'])
    expect(signInOptions(own, false)).toHaveLength(2)
  })
})

describe('what is saved', () => {
  it('leaves out secrets that were not typed or do not count', () => {
    const typed = { ...ownDraft(own[0]), name: ' Lab ', password: 'x', private_key: 'left over', enable_password: 'left over' }
    expect(ownInput(typed)).toEqual({ name: 'Lab', user: 'ann', sign_in: 'password', enable: false, password: 'x' })
    expect(ownInput(ownDraft(own[0]))).not.toHaveProperty('password')
  })
})
