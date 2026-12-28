import { describe, expect, it } from 'vitest'
import { choicesToSave, dayText, reminderText } from './custom-fields'

describe('custom fields', () => {
  it('says when a date reminds', () => {
    expect(reminderText({ warn_days: 60, high_days: 14 })).toBe('60 and 14 days before')
    expect(reminderText({ warn_days: 30, high_days: 0 })).toBe('30 days before, and on the day')
    expect(reminderText({ warn_days: 1, high_days: 1 })).toBe('1 day before')
    expect(reminderText({ warn_days: null, high_days: null })).toBeNull()
  })

  it('writes a day the same in every time zone', () => {
    expect(dayText('2027-03-01')).toBe('Mar 1, 2027')
    expect(dayText('soon')).toBe('soon')
  })

  it('keeps the old name of a renamed choice and skips empty rows', () => {
    expect(
      choicesToSave([
        { row: 0, was: 'Network', name: ' Net ' },
        { row: 1, was: null, name: '' },
      ]),
    ).toEqual([{ name: 'Net', was: 'Network' }])
  })
})
