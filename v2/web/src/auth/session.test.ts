import { describe, expect, it } from 'vitest'
import { safeNext } from './session'

describe('safeNext', () => {
  it.each([
    ['/hosts?state=down#x', '/hosts?state=down#x'],
    [null, '/'],
    ['', '/'],
    ['hosts', '/'],
    ['//evil.example', '/'],
    ['/\\evil.example', '/'],
    ['/.//evil.example', '/'],
    ['/\t/evil.example', '/'],
    ['https://evil.example/', '/'],
    ['/login?next=/login', '/'],
  ])('%s goes to %s', (next, want) => expect(safeNext(next)).toBe(want))
})
