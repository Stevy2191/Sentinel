import { useState } from 'react'
import { Checkbox, Select, TextInput } from '../ui'
import type { Levels, SettingDef } from './settings'

type Side = 'high' | 'low'
type Typed = Record<string, string>

const number = (text = '') => (text.trim() === '' || !Number.isFinite(Number(text)) ? undefined : Number(text))

/** Without what is empty; '' when nothing is left. */
function written(typed: Typed): string {
  const pair = (side: string) => {
    const [warning, critical, ok] = ['warning', 'critical', 'ok'].map((l) => number(typed[`${side}.${l}`]))
    return warning === undefined && critical === undefined ? undefined : { warning, critical, ok }
  }
  const [high, low] = [pair('high'), pair('low')]
  const [warning, critical] = [number(typed['full.warning']), number(typed['full.critical'])]
  // 0 is never. Left out, the profile's own days count.
  const none = warning === 0 || critical === 0
  const full_in_days = none ? {} : warning === undefined && critical === undefined ? undefined : { warning, critical }
  const [drop, rise] = [number(typed.drop), number(typed.rise)]
  const change = drop === undefined && rise === undefined ? undefined : { drop_percent: drop, rise_percent: rise, since: typed.since === 'before' ? ('before' as const) : ('usual' as const) }
  if (!high && !low && !change && (!full_in_days || none)) return ''
  return JSON.stringify({ high, low, for_minutes: number(typed.minutes) ?? 0, full_in_days, change } satisfies Levels)
}

/** From when on a value is a problem. The value is JSON: `{}` is never, ''
 * is not set. */
export function LevelsField({ def, value, onChange }: { def: SettingDef; value: string; onChange: (value: string) => void }) {
  const [typed, setTyped] = useState<Typed>(() => {
    const now = (value ? JSON.parse(value) : {}) as Levels
    const text = (n?: number | null) => (n === undefined || n === null ? '' : String(n))
    const side = (name: string, of: Levels['high']) => ({ [`${name}.warning`]: text(of?.warning), [`${name}.critical`]: text(of?.critical), [`${name}.ok`]: text(of?.ok) })
    return {
      ...side('high', now.high),
      ...side('low', now.low),
      ...side('full', now.full_in_days && (now.full_in_days.warning ?? now.full_in_days.critical) === undefined ? { warning: 0 } : now.full_in_days),
      minutes: text(now.for_minutes || undefined),
      drop: text(now.change?.drop_percent),
      rise: text(now.change?.rise_percent),
      since: now.change?.since ?? 'usual',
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
  const box = (key: string, label: string, help?: string) => (
    <TextInput key={key} label={label} help={help} inputMode="decimal" value={typed[key] ?? ''} disabled={never} onChange={(e) => change(key, e.target.value)} />
  )
  const unit = def.unit ? ` (${def.unit})` : ''
  const below = (side: Side) => (side === 'low' ? ' or below' : '')
  const more = sides.some((s) => typed[`${s}.ok`]) || !!typed.drop || !!typed.rise
  return (
    <fieldset className="space-y-3">
      <legend className="sr-only">{def.name}</legend>
      <div className="grid grid-cols-2 gap-3">{sides.flatMap((s) => [box(`${s}.warning`, `Warning at${below(s)}${unit}`), box(`${s}.critical`, `Critical at${below(s)}${unit}`)])}</div>
      {def.fills && (
        <div className="grid grid-cols-2 gap-3">
          {box('full.warning', 'Warning when full in (days)', 'Empty: as the device’s profile says. 0: never.')}
          {box('full.critical', 'Critical when full in (days)')}
        </div>
      )}
      {box('minutes', 'Only after (minutes)')}
      <details open={more || undefined} className="rounded-lg border border-line px-4 py-3">
        <summary className="cursor-pointer text-sm font-medium">More levels</summary>
        <div className="mt-3 space-y-3">
          <div className="grid grid-cols-2 gap-3">
            {sides.map((s) => box(`${s}.ok`, `OK again at${s === 'low' ? ' or above' : ' or below'}${unit}`, 'So that a value near the level does not come and go.'))}
          </div>
          {def.moves && (
            <>
              <Select
                label="Compare it with"
                value={typed.since}
                disabled={never}
                onChange={(e) => change('since', e.target.value)}
                options={[
                  { value: 'usual', label: 'what is usual at this hour of the week' },
                  { value: 'before', label: 'the hour before' },
                ]}
              />
              <div className="grid grid-cols-2 gap-3">
                {box('drop', 'Warning when it falls by (%)')}
                {box('rise', 'Warning when it goes up by (%)')}
              </div>
            </>
          )}
        </div>
      </details>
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
