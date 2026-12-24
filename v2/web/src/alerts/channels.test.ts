import { describe, expect, it } from 'vitest'
import { newAction, newStep } from './actions'
import { CHANNEL_KINDS, channelDraft, channelInput, channelState, sharedHelp, usedFor, type ChannelDetail } from './channels'
import type { Channel } from './media'

const saved: ChannelDetail = { id: 4, kind: 'ntfy', built_in: false, name: 'Phones', enabled: true, address: null, settings: { url: 'https://ntfy.example.org' }, secrets_set: ['token'], header_names: [], server: null, not_ready: null, last_error: null }
const row: Channel = { id: 4, kind: 'ntfy', name: 'Phones', enabled: true, not_ready: null, personal: true, shared: true, sent: 3, failed: 0 }

describe('channelInput', () => {
  it('leaves a saved secret alone unless it is typed anew or forgotten', () => {
    const d = channelDraft('ntfy', saved)
    expect(channelInput(d).settings).toEqual({ url: 'https://ntfy.example.org' })
    expect(channelInput({ ...d, forget: ['token'] }).settings).toEqual({ url: 'https://ntfy.example.org', token: '' })
    expect(channelInput({ ...d, forget: ['token'], values: { ...d.values, token: 'tk_new' } }).settings.token).toBe('tk_new')
  })

  it('sends an option as on or off', () => {
    const d = channelDraft('pushover', { ...saved, kind: 'pushover', settings: { emergency: true } })
    expect(channelInput(d).settings).toEqual({ emergency: true })
    expect(channelInput({ ...d, values: { emergency: 'false' } }).settings).toEqual({ emergency: false })
  })

  it('keeps the values of saved headers', () => {
    const d = channelDraft('webhook', { ...saved, kind: 'webhook', settings: { method: 'PUT' }, header_names: ['X-Key'] })
    const headers = [...d.headers, { key: 9, name: ' X-New ', value: 'v', saved: false }, { key: 10, name: '', value: '', saved: false }]
    expect(channelInput({ ...d, headers }).settings).toEqual({ method: 'PUT', headers: [{ name: 'X-Key' }, { name: 'X-New', value: 'v' }] })
  })
})

it('says where people set their own address', () => {
  expect(sharedHelp(CHANNEL_KINDS.ntfy!)).toContain('Each person’s own topic is set under Users and media.')
  expect(sharedHelp(CHANNEL_KINDS.webex!)).toContain('own email address in Webex is')
})

it('sums up a channel', () => {
  expect(channelState(row).word).toBe('ok')
  expect(channelState({ ...row, failed: 1 }).word).toBe('1 failure')
  expect(channelState({ ...row, failed: 1, not_ready: 'No token.' }).word).toBe('not set up')
  expect(channelState({ ...row, enabled: false, not_ready: 'No token.' }).word).toBe('off')
  const post = { ...newAction(), id: 1, name: 'Tell the space', built_in: false, running: 0, steps: [{ ...newStep(), to: [{ kind: 'channel' as const, id: 4 }] }] }
  expect(usedFor(row, [post])).toBe('People who chose it, Tell the space')
  expect(usedFor({ ...row, id: 5, personal: false }, [post])).toBe('')
})
