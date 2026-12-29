import { fieldError } from '../api/field-error'
import { cx } from '../ui'
import type { Level, LevelDef } from './files'

const BOX = 'h-9 rounded-md border border-line bg-bg px-2 text-sm text-fg disabled:opacity-50'

interface LevelRowProps {
  def: LevelDef
  level: Level
  onChange: (level: Level) => void
  /** Of the last save. */
  error: unknown
}

/** One thing to warn about, with how much of it. */
export function LevelRow({ def: { key, label, units }, level, onChange, error }: LevelRowProps) {
  const wrong = level.on ? fieldError(error, `params.${key}`) : undefined
  return (
    <li className="py-2">
      <div className="flex min-h-9 flex-wrap items-center gap-x-3 gap-y-2 text-sm">
        <label className={cx('flex flex-1 basis-60 items-center gap-3', !level.on && 'text-muted')}>
          <input type="checkbox" checked={level.on} onChange={(e) => onChange({ ...level, on: e.target.checked })} className="h-4 w-4 accent-brand" />
          {label}
        </label>
        <span className="flex gap-2">
          <input
            aria-label={`How much: ${label}`}
            aria-invalid={wrong ? true : undefined}
            inputMode="decimal"
            disabled={!level.on}
            required
            value={level.text}
            onChange={(e) => onChange({ ...level, text: e.target.value })}
            className={cx(BOX, 'w-20 text-right', wrong && 'border-crit')}
          />
          {units && (
            <select aria-label={`Unit: ${label}`} disabled={!level.on} value={level.unit} onChange={(e) => onChange({ ...level, unit: e.target.value })} className={BOX}>
              {Object.keys(units).map((u) => (
                <option key={u}>{u}</option>
              ))}
            </select>
          )}
        </span>
      </div>
      {wrong && <p className="mt-1 text-sm text-crit">{wrong}</p>}
    </li>
  )
}
