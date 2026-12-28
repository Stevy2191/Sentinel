import { expect, it } from 'vitest'
import { roughly } from './retired'

it('says about how long', () => {
  const day = 86_400
  expect([800 * day, 400 * day, 60 * day, 59 * day, day, day - 1, 60].map(roughly)).toEqual(['2 y', '13 mo', '1 mo', '59 d', '1 d', '23 h', 'Under 1 h'])
})
