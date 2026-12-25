import { useState } from 'react'
import { Checkbox, TextInput } from '../ui'
import type { Levels, SettingDef } from './settings'

type Side = 'high' | 'low'
type Level = 'warning' | 'critical'

const number = (text: string) => (text.trim() === '' || !Number.isFinite(Number(text)) ? undefined : Number(text))

/** Without what is empty; '' when nothing is left. */
function written(typed: Record<string, string>): string {
  const pair = (side: Side) => {
    const warning = number(typed[`${side}.warning`] ?? '')
    const critical = number(typed[`${side}.critical`] ?? '')
    return warning === undefined && critical === undefined ? undefined : { warning, critical }
  }
  const [high, low] = [pair('high'), pair('low')]
  return high || low ? JSON.stringify({ high, low, for_minutes: number(typed.minutes ?? '') ?? 0 } satisfies Levels) : ''
}

/** From when on a value is a problem. The value is JSON: `{}` is never, ''
 * is not set. */
export function LevelsField({ def, value, onChange }: { def: SettingDef; value: string; onChange: (value: string) => void }) {
  const [typed, setTyped] = useState<Record<string, string>>(() => {
    const now = (value ? JSON.parse(value) : {}) as Levels
    const text = (n?: number) => (n === undefined ? '' : String(n))
    return {
      'high.warning': text(now.high?.warning),
      'high.critical': text(now.high?.critical),
      'low.warning': text(now.low?.warning),
      'low.critical': text(now.low?.critical),
      minutes: text(now.for_minutes || undefined),
    }
  })
  const never = value !== '' && written(typed) === ''
  const change = (key: string, text: string) => {
    const next = { ...typed, [key]: text }
    setTyped(next)
    onChange(written(next))
  }
  // What is set already shows, also on a side that is not asked for.
  const sides = (['high', 'low'] as const).filter((s) => def.side === s || def.side === 'both' || typed[`${s}.warning`] || typed[`${s}.critical`])
  const field = (side: Side, level: Level) => (
    <TextInput
      key={`${side}.${level}`}
      label={`${level === 'warning' ? 'Warning' : 'Critical'} at${side === 'low' ? ' or below' : ''}${def.unit ? ` (${def.unit})` : ''}`}
      inputMode="decimal"
      value={typed[`${side}.${level}`]}
      disabled={never}
      onChange={(e) => change(`${side}.${level}`, e.target.value)}
    />
  )
  return (
    <fieldset className="space-y-3">
      <legend className="sr-only">{def.name}</legend>
      <div className="grid grid-cols-2 gap-3">{sides.flatMap((s) => [field(s, 'warning'), field(s, 'critical')])}</div>
      <TextInput label="Only after (minutes)" inputMode="numeric" value={typed.minutes} disabled={never} onChange={(e) => change('minutes', e.target.value)} />
      <Checkbox
        label="Never a problem"
        help="It is measured, and nobody is told."
        checked={never}
        onChange={(e) => {
          setTyped({})
          onChange(e.target.checked ? '{}' : '')
        }}
      />
    </fieldset>
  )
}
