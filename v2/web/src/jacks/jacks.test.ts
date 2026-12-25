import { expect, test } from 'vitest'
import { fitting, jackText, type Jack } from './jacks'

const jack = (host: string, port: string, room: string, name: string): Jack => ({ host: { id: 1, name: host }, port: { id: 1, name: port }, room, jack: name })

test('a jack in words', () => {
  expect(jackText({ room: 'Room 214', jack: '2B-17' })).toBe('Room 214, jack 2B-17')
  expect(jackText({ room: '', jack: '2B-17' })).toBe('jack 2B-17')
  expect(jackText({ room: 'Lobby', jack: '' })).toBe('Lobby')
})

test('jacks by any of their words', () => {
  const all = [jack('core-sw-01', '0/3', 'Room 118', '1A-03'), jack('annex-acc-01', '0/3', 'Room 214', '2B-03')]
  expect(fitting(all, 'annex 214')).toEqual([all[1]])
  expect(fitting(all, '0/3')).toHaveLength(2)
  expect(fitting(all, ' ')).toHaveLength(2)
  expect(fitting(all, 'core 214')).toEqual([])
})
