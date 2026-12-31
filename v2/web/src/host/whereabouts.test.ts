import { describe, expect, it } from 'vitest'
import { moves, unclearText, worthSaying, type AtSite, type Whereabouts } from './whereabouts'

const HQ = { id: 1, name: 'HQ' }
const ANNEX = { id: 2, name: 'Annex' }
const stay = (site: typeof HQ, since: number, until: number | null): AtSite => ({ site, switch: null, port: null, since, seen: until ?? since, until })
const where = (more: Partial<Whereabouts>): Whereabouts => ({ home: HQ, now: stay(HQ, 100, null), away: false, always_there: false, cannot_tell: null, before: [], ...more })

describe('where a host runs', () => {
  it('says nothing of a host that never moved', () => {
    expect(worthSaying(where({}))).toBe(false)
    expect(worthSaying(where({ now: null }))).toBe(false)
    expect(worthSaying(where({ before: [stay(ANNEX, 50, 100)] }))).toBe(true)
  })

  it('lists the moves, the latest first', () => {
    const w = where({ now: stay(ANNEX, 300, null), before: [stay(HQ, 200, 300), stay(ANNEX, 100, 200), stay(HQ, 0, 100)] })
    expect(moves(w)).toEqual([
      { from: 'HQ', to: 'Annex', at: 300 },
      { from: 'Annex', to: 'HQ', at: 200 },
      { from: 'HQ', to: 'Annex', at: 100 },
    ])
    expect(moves(where({}))).toEqual([])
  })

  it('says why it cannot tell', () => {
    expect(unclearText({ why: 'both', site: HQ, other: ANNEX })).toContain('HQ and Annex')
    expect(unclearText({ why: 'unread', site: ANNEX, other: null })).toContain('the link to Annex')
    expect(unclearText({ why: 'behind', site: ANNEX, other: null })).toContain('a switch at Annex')
  })
})
