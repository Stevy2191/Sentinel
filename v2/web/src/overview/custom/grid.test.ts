import { describe, expect, it } from 'vitest'
import { FIRST, needs, styleOf, titleOf, TOPICS, type PageBox } from './boxes'
import { freePlace, move, nudge, resize, rows, settle } from './grid'

const box = (x: number, y: number, w: number, h: number): PageBox => ({ show: 'hosts', style: 'ring', x, y, w, h })
const places = (all: PageBox[]) => all.map((b) => [b.x, b.y, b.w, b.h].join(' '))
const apart = (all: PageBox[]) => all.every((a, i) => all.every((b, j) => i === j || a.x >= b.x + b.w || b.x >= a.x + a.w || a.y >= b.y + b.h || b.y >= a.y + a.h))

describe('the grid of an Overview page', () => {
  it('leaves no empty rows', () => {
    expect(places(settle([box(0, 3, 6, 2), box(6, 9, 6, 2), box(0, 5, 6, 2)]))).toEqual(['0 0 6 2', '6 0 6 2', '0 2 6 2'])
  })

  it('makes room for a box that is moved', () => {
    const all = [box(0, 0, 6, 4), box(6, 0, 6, 4), box(0, 4, 12, 2)]
    // To the left of the other: that one goes below it.
    const moved = move(all, 1, { x: 0, y: 0 })
    expect(places(moved)).toEqual(['0 4 6 4', '0 0 6 4', '0 8 12 2'])
    // Down past the middle of the last: they change places.
    expect(places(move(all, 0, { x: 0, y: 3 }))).toEqual(['0 6 6 4', '6 0 6 4', '0 4 12 2'])
    expect(apart(move(all, 0, { x: 3, y: 1 }))).toBe(true)
    // Up past the middle of what is above.
    expect(places(move(all, 2, { x: 0, y: 2 }))).toEqual(['0 2 6 4', '6 2 6 4', '0 0 12 2'])
    expect(places(move(all, 2, { x: 0, y: 3 }))).toEqual(places(all))
    // Not off the page.
    expect(places(move(all, 0, { x: 40, y: -3 }))[0]).toBe('6 0 6 4')
  })

  it('moves with the arrow keys as far as it takes to change something', () => {
    const all = [box(0, 0, 6, 4), box(6, 0, 6, 4), box(0, 4, 6, 2)]
    expect(places(nudge(all, 0, 0, 1))).toEqual(['0 2 6 4', '6 0 6 4', '0 0 6 2'])
    expect(places(nudge(all, 2, 0, -1))[2]).toBe('0 0 6 2')
    expect(nudge(all, 1, 1, 0)).toEqual(all)
  })

  it('keeps sizes within the page', () => {
    const all = [box(6, 0, 4, 4), box(0, 0, 6, 4)]
    expect(places(resize(all, 0, { w: 40, h: 1 }))[0]).toBe('6 0 6 2')
    expect(places(resize(all, 1, { w: 8, h: 4 }))).toEqual(['6 4 4 4', '0 0 8 4'])
  })

  it('finds a free place for a new box', () => {
    const all = [box(0, 0, 6, 4), box(0, 4, 12, 2)]
    expect(freePlace(all, 6, 4)).toEqual({ x: 6, y: 0 })
    expect(freePlace(all, 8, 2)).toEqual({ x: 0, y: 6 })
    expect(rows(all)).toBe(6)
  })
})

describe('what a box can show', () => {
  it('starts with a page that fits', () => {
    expect(settle(FIRST)).toEqual(FIRST)
    expect(apart(FIRST)).toBe(true)
    for (const b of FIRST) expect(styleOf(b), titleOf(b)).toBeDefined()
  })

  it('has twelve ways to show hosts and services', () => {
    for (const key of ['hosts', 'services']) expect(TOPICS.find((t) => t.key === key)?.styles).toHaveLength(12)
  })

  it('asks the server only for what is shown', () => {
    expect(needs(FIRST)).toBe('hosts=counts&services=counts,day,limits')
    expect(needs([{ show: 'services', style: 'names' }])).toBe('services=counts,names')
    expect(needs([{ show: 'extras', style: 'clock' }])).toBe('')
    expect(titleOf({ show: 'hosts', style: 'day' })).toBe('Hosts, last 24 hours')
    expect(titleOf({ show: 'from-later', style: 'x' })).toBe('Unknown box')
  })
})
