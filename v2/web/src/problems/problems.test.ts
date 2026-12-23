import { describe, expect, it } from 'vitest'
import { readList } from '../list/list-state'
import { hoursFrom, PROBLEM_FILTERS, PROBLEM_SORTS, problemQuery, problemTitle, skippedText } from './problems'

const query = (address: string) => problemQuery(readList(new URLSearchParams(address), PROBLEM_FILTERS, PROBLEM_SORTS))

describe('problems', () => {
  it('asks for open ones that are not suppressed by default', () => {
    expect(query('')).toBe('limit=50&suppressed=false')
    expect(query('suppressed=yes&acked=no')).toBe('limit=50&acked=false')
  })

  it('keeps the other filters, the sorting and the page', () => {
    expect(query('q=annex&severity=high&sort=opened&dir=desc&page=2')).toBe('q=annex&severity=high&sort=opened&dir=desc&limit=50&offset=50&suppressed=false')
  })

  it('looks back', () => {
    expect(query('state=recent&suppressed=yes')).toBe('limit=50&state=all&hours=24')
    expect(query('state=closed')).toBe('limit=50&state=closed')
  })

  it('names a problem', () => {
    expect(problemTitle({ service: '', trigger: '' })).toBe('Host is down')
    expect(problemTitle({ service: 'Ping', trigger: '' })).toBe('Ping')
    expect(problemTitle({ service: 'Ping', trigger: 'Slow' })).toBe('Ping: Slow')
    expect(problemTitle({ service: '', trigger: 'Disk nearly full' })).toBe('Disk nearly full')
  })

  it('says what was left alone', () => {
    expect(skippedText([{ id: 1, reason: 'It is already closed.' }, { id: 2, reason: 'It is already closed.' }, { id: 3, reason: 'It was not found.' }])).toBe(
      '2 left alone: It is already closed. 1 left alone: It was not found.',
    )
  })

  it('counts hours from now', () => {
    expect(hoursFrom(Date.parse('2026-12-23T22:00:00Z'), '4')).toBe('2026-12-24T02:00:00.000Z')
  })
})
