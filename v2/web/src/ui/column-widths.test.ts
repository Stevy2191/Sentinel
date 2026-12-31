import { expect, it } from 'vitest'
import { fitWidths, moveBorder } from './column-widths'

const round = (w: number[]) => w.map(Math.round)

it('takes room from the widest column first', () => {
  expect(round(fitWidths([100, 150, 900], [56, 56, 56], 800))).toEqual([100, 150, 550])
  expect(round(fitWidths([100, 600, 900], [56, 56, 56], 800))).toEqual([100, 350, 350])
})

it('fills the room when there is some left', () => {
  expect(round(fitWidths([100, 300], [56, 56], 800))).toEqual([200, 600])
})

it('never goes below what a column needs', () => {
  expect(fitWidths([300, 300], [250, 56], 100)).toEqual([250, 56])
  expect(round(fitWidths([300, 300], [250, 56], 400))).toEqual([250, 150])
})

it('moves a border and keeps the width of the list', () => {
  const least = [56, 56, 56]
  expect(moveBorder([100, 200, 100], least, 0, 50)).toEqual([150, 150, 100])
  // The neighbor has nothing left to give, so the next one does.
  expect(moveBorder([100, 200, 100], least, 0, 170)).toEqual([270, 56, 74])
  expect(moveBorder([100, 200, 100], least, 0, 999)).toEqual([288, 56, 56])
  expect(moveBorder([100, 200, 100], least, 1, -999)).toEqual([100, 56, 244])
})
