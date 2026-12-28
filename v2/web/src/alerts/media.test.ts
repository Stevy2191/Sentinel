import { describe, expect, it } from 'vitest'
import { andUp, blocked, type Channel, type Media } from './media'

const email: Channel = { id: 1, kind: 'email', name: 'Email', enabled: true, not_ready: null, personal: true, shared: false, sent: 0, failed: 0 }
const media: Media = { id: 1, channel_id: 1, channel: 'Email', channel_kind: 'email', address: null, send_to: 'alex@example.org', min_severity: 'warning', time_period_id: 1, time_period: 'Always', enabled: true }

describe('media', () => {
  it('says which severities', () => {
    expect([andUp('information'), andUp('high'), andUp('disaster')]).toEqual(['All', 'High and up', 'Disaster only'])
  })
  it('says why nothing gets there', () => {
    expect(blocked(media, [email])).toBeNull()
    expect(blocked({ ...media, send_to: null }, [email])).toBe('The account has no address.')
    expect(blocked(media, [{ ...email, enabled: false }])).toBe('Email is turned off.')
    expect(blocked(media, [{ ...email, not_ready: 'Set the mail server first.' }])).toBe('Set the mail server first.')
  })
})
