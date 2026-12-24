import { expect, it } from 'vitest'
import { changes, ownText, textFor, textKey, type Texts } from './texts'

const texts: Texts = {
  standard: [{ event: 'problem', about: '', subject: 'S', body: 'standard' }],
  changed: [
    { event: 'problem', channel_id: null, subject: 'A', body: 'every channel' },
    { event: 'problem', channel_id: 4, subject: 'C', body: 'channel 4' },
  ],
  macros: [],
}

it('uses the text of the channel, then the one for all, then the standard one', () => {
  expect(textFor(texts, {}, 'problem', 4).body).toBe('channel 4')
  expect(textFor(texts, {}, 'problem', 5).body).toBe('every channel')
  expect(textFor(texts, { [textKey('problem', 4)]: null }, 'problem', 4).body).toBe('every channel')
  expect(textFor(texts, { [textKey('problem', null)]: null }, 'problem', 5).body).toBe('standard')
  expect(ownText(texts, {}, 'problem', 5)).toBeNull()
})

it('saves only what is different', () => {
  const same = { subject: 'C', body: 'channel 4' }
  expect(changes(texts, { 'problem/4': same, 'problem/7': null })).toEqual([])
  const other = { ...same, body: 'x' }
  expect(changes(texts, { 'problem/4': other, 'problem/': null })).toEqual([
    { key: 'problem/4', event: 'problem', channel: 4, text: other },
    { key: 'problem/', event: 'problem', channel: null, text: null },
  ])
})
