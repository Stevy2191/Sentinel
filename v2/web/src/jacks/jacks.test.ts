import { expect, test } from 'vitest'
import { jackText } from './jacks'

test('a jack in words', () => {
  expect(jackText({ room: 'Room 214', jack: '2B-17' })).toBe('Room 214, jack 2B-17')
  expect(jackText({ room: '', jack: '2B-17' })).toBe('jack 2B-17')
  expect(jackText({ room: 'Lobby', jack: '' })).toBe('Lobby')
})
