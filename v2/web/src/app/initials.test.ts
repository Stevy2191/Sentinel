import { expect, it } from 'vitest'
import { initials } from './initials'

it.each([
  ['Alex Morgan', 'AM'],
  ['alex', 'A'],
  ['Mary Ann de Silva', 'MS'],
  ['  ', '?'],
])('%s is %s', (name, want) => expect(initials(name)).toBe(want))
