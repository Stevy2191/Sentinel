import { describe, expect, it } from 'vitest'
import { credentialDraft, credentialInput, detailsText, failing, usedByText, type Credential } from './credentials'

const v3: Credential = {
  id: 3,
  name: 'network-ro',
  kind: 'snmp_v3',
  user: 'sentinel',
  auth: 'sha256',
  privacy: 'aes256',
  encrypted: true,
  secrets_set: ['auth_password', 'privacy_password'],
  folders: [{ id: 1, name: 'All hosts' }],
  host_groups: [],
  used_by: ['the folder All hosts'],
  hosts: 512,
  last_worked: null,
  last_failed: null,
}

describe('credentials', () => {
  it('says what one is without its secrets', () => {
    expect(detailsText(v3)).toBe('User sentinel · SHA-256 / AES-256')
    expect(detailsText({ ...v3, privacy: 'none' })).toBe('User sentinel · SHA-256 / not encrypted')
    expect(detailsText({ ...v3, kind: 'snmp_v2c', user: null })).toBe('Community ••••••')
    expect(usedByText(v3)).toBe('The folder All hosts · 512 hosts')
    expect(usedByText({ used_by: [], hosts: 0 })).toBe('Not used yet')
  })

  it('sends only the secrets that were typed and fit the kind', () => {
    const draft = credentialDraft(v3)
    expect(credentialInput(draft)).toEqual({ name: 'network-ro', kind: 'snmp_v3', user: 'sentinel', auth: 'sha256', privacy: 'aes256', folders: [1], host_groups: [] })
    const secrets = { community: 'c', auth_password: 'a-secret', privacy_password: 'p-secret', password: '', private_key: '', enable_password: '' }
    expect(credentialInput({ ...draft, secrets, privacy: 'none' })).toMatchObject({ auth_password: 'a-secret' })
    expect(credentialInput({ ...draft, secrets, privacy: 'none' })).not.toHaveProperty('privacy_password')
    expect(credentialInput({ ...draft, secrets, kind: 'snmp_v2c' })).toEqual({ name: 'network-ro', kind: 'snmp_v2c', community: 'c', folders: [1], host_groups: [] })
  })

  it('fails when the last use did', () => {
    const at = (t: string, error: string | null = null) => ({ at: t, host: null, error })
    const [early, late] = ['2026-12-24T10:00:00Z', '2026-12-24T11:00:00Z']
    expect(failing(v3)).toBeNull()
    expect(failing({ last_worked: at(early), last_failed: at(late, 'No answer.') })?.error).toBe('No answer.')
    expect(failing({ last_worked: at(late), last_failed: at(early, 'No answer.') })).toBeNull()
  })
})
