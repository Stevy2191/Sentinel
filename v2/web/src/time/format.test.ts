import { describe, expect, it } from 'vitest'
import { dayStyle, formatTime, isTimeZone, lasted, pickZone, relative, timeTitle } from './format'

const at = new Date('2026-12-23T03:04:05Z')
const plus = (s: number) => new Date(at.getTime() + s * 1000)

describe('times', () => {
  it('shows the chosen zone, across the date line', () => {
    expect(formatTime(at, 'America/Chicago')).toBe('Dec 22, 21:04')
    expect(formatTime(at, 'UTC', 'full')).toBe('Dec 23, 2026, 03:04:05')
  })
  it('writes midnight as 00:00', () => {
    expect(formatTime(new Date('2026-12-23T00:00:00Z'), 'UTC', 'clock')).toBe('00:00')
  })
  it('picks the first usable zone', () => {
    expect(isTimeZone('Mars/Olympus')).toBe(false)
    expect(pickZone(null, 'Mars/Olympus', 'Europe/Oslo')).toBe('Europe/Oslo')
  })
  it('says how long ago', () => {
    expect(relative(at, plus(10))).toBe('just now')
    expect(relative(at, plus(50))).toBe('1 min ago')
    expect(relative(at, plus(720))).toBe('12 min ago')
    expect(relative(at, plus(3580))).toBe('1 h ago')
    expect(relative(at, plus(3 * 86_400))).toBe('3 d ago')
    expect(relative(at, plus(-7200))).toBe('in 2 h')
  })
  it('says how long it lasted', () => {
    const min = 60_000
    expect(lasted(20_000)).toBe('under 1 min')
    expect(lasted(-5)).toBe('under 1 min')
    expect(lasted(12 * min)).toBe('12 min')
    expect(lasted(190 * min)).toBe('3 h 10 min')
    expect(lasted(120 * min)).toBe('2 h')
    expect(lasted(27 * 60 * min + 5 * min)).toBe('1 d 3 h')
    expect(lasted(48 * 60 * min + 5 * min)).toBe('2 d')
  })
  it('leaves out what goes without saying', () => {
    const show = (s: number) => formatTime(plus(s), 'UTC', dayStyle(plus(s), at, 'UTC'))
    expect(show(-3600)).toBe('02:04')
    expect(show(-86_400)).toBe('Dec 22')
    expect(show(-400 * 86_400)).toBe('Nov 18, 2025')
  })
  it('puts UTC in the hover text', () => {
    expect(timeTitle(at, plus(720))).toBe('Dec 23, 2026, 03:04:05 UTC · 12 min ago')
  })
})
