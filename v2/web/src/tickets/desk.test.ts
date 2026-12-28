import { describe, expect, it } from 'vitest'
import { choices, deskInput, deskState, fieldsText, ticketText, withField, type Desk } from './desk'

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
  fields: [],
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

  it('offers first what tickets had together', () => {
    const used = {
      fields: [
        { id: 'cf_area', name: 'Area' },
        { id: 'cf_kind', name: 'Kind' },
      ],
      used: [
        ['Network', 'Wired'],
        ['Network', 'Wireless'],
        ['Hardware', 'Printer'],
        ['Hardware', ''],
      ],
    }
    const area = { id: 'cf_area', name: 'Area', value: 'Network' }
    expect(choices(used, [area], 'cf_kind')).toEqual({ together: ['Wired', 'Wireless'], others: ['Printer'] })
    // Its own value does not narrow it, so it can be changed.
    expect(choices(used, [area], 'cf_area')).toEqual({ together: ['Hardware', 'Network'], others: [] })
    expect(choices(used, [area], 'cf_gone')).toEqual({ together: [], others: [] })
  })

  it('fills in fields', () => {
    const area = { id: 'cf_area', name: 'Area', value: 'Network' }
    const both = withField([area], { id: 'cf_kind', name: '', value: 'Wired' })
    expect(fieldsText(both)).toBe('Area: Network, cf_kind: Wired')
    expect(withField(both, { ...area, value: 'Hardware' })[0]?.value).toBe('Hardware')
    expect(withField(both, { ...area, value: '' })).toHaveLength(1)
  })

  it('describes a ticket', () => {
    const t = { state: 'open' as const, number: '101', status: 'Open', assignee: 'Alex Kim', waits_for_fix: false }
    expect(ticketText(t)).toBe('Open, Alex Kim')
    expect(ticketText({ ...t, assignee: null })).toBe('Open')
    expect(ticketText({ ...t, state: 'gone' })).toBe('deleted or merged there')
  })
})
