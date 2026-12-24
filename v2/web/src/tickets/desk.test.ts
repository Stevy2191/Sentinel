import { describe, expect, it } from 'vitest'
import { deskInput, deskState, ticketText, type Desk } from './desk'

const desk: Desk = {
  connected: true,
  data_center: 'us',
  client_id: '1000.ABC',
  scopes: 'Desk.tickets.ALL',
  not_ready: null,
  paused_until: null,
  last_error: null,
  enabled: true,
  organization: null,
  contact_email: 'sentinel@example.org',
  open_status: 'Open',
  closed_status: 'Closed',
  wait_from: 'high',
  reuse_hours: 24,
  routes: [],
  otherwise: null,
}

describe('the service desk', () => {
  it('says how it does', () => {
    expect(deskState(desk).word).toBe('ok')
    expect(deskState({ ...desk, last_error: 'x' }).word).toBe('trouble')
    expect(deskState({ ...desk, not_ready: 'x' }).word).toBe('not finished')
    expect(deskState({ ...desk, enabled: false }).word).toBe('off')
    expect(deskState({ ...desk, connected: false }).word).toBe('not set up')
  })

  it('sends only what people set', () => {
    expect(Object.keys(deskInput(desk))).not.toContain('client_id')
    expect(deskInput(desk).wait_from).toBe('high')
  })

  it('describes a ticket', () => {
    const t = { state: 'open' as const, number: '101', status: 'Open', assignee: 'Alex Kim', waits_for_fix: false }
    expect(ticketText(t)).toBe('Open, Alex Kim')
    expect(ticketText({ ...t, assignee: null })).toBe('Open')
    expect(ticketText({ ...t, state: 'gone' })).toBe('deleted or merged there')
  })
})
