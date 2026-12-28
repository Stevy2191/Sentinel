import { describe, expect, it } from 'vitest'
import { eventsText, webhookDraft, webhookInput, webhookState, type Webhook } from './webhooks'

const saved: Webhook = { id: 1, name: 'Automation', enabled: true, server: 'https://automation.example.org', header_names: ['Authorization'], events: ['problem.closed', 'problem.opened'], min_severity: 'high', paused_until: null, not_ready: null, last_error: null }

describe('webhooks', () => {
  it('leaves saved secrets out unless there are new ones', () => {
    const d = webhookDraft(saved)
    expect(webhookInput(d)).toEqual({ name: 'Automation', enabled: true, events: ['problem.opened', 'problem.closed'], min_severity: 'high', headers: [{ name: 'Authorization' }] })
    const changed = webhookInput({ ...d, url: ' https://b.example.org ', headers: [...d.headers.map((h) => ({ ...h, value: 'new' })), { key: 9, name: ' ', value: 'x', saved: false }] })
    expect(changed).toMatchObject({ url: 'https://b.example.org', headers: [{ name: 'Authorization', value: 'new' }] })
  })

  it('says how it does, the worst first', () => {
    expect(webhookState(saved).word).toBe('ok')
    expect(webhookState({ ...saved, last_error: 'HTTP 500' }).word).toBe('failing')
    expect(webhookState({ ...saved, last_error: 'timeout', paused_until: '2026-12-24T08:00:00Z' }).word).toBe('no answer')
    expect(webhookState({ ...saved, enabled: false, not_ready: 'No key' }).word).toBe('off')
  })

  it('sums up the events', () => {
    expect(eventsText(saved.events)).toBe('Problems (2 of 9)')
    expect(eventsText(['change.created', 'change.updated', 'change.deleted', 'problem.opened'])).toBe('Problems (1 of 9), Configuration')
  })
})
