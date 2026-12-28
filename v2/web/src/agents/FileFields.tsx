import { fieldError } from '../api/field-error'
import { TextInput, cx } from '../ui'
import { LEVELS, type FileDraft, type Level, type LevelKey } from './files'

interface FileFieldsProps {
  /** Name of the host. */
  host: string
  name: string
  onName: (name: string) => void
  draft: FileDraft
  onChange: (draft: FileDraft) => void
  /** Of the last save. */
  error: unknown
  /** The name is taken. */
  taken?: string
}

const BOX = 'h-9 rounded-md border border-line bg-bg px-2 text-sm text-fg disabled:opacity-50'

/** Which file or folder, and when it is a problem. */
export function FileFields({ host, name, onName, draft, onChange, error, taken }: FileFieldsProps) {
  const set = (key: LevelKey, level: Partial<Level>) => onChange({ ...draft, levels: { ...draft.levels, [key]: { ...draft.levels[key], ...level } } })
  return (
    <div className="space-y-4">
      <TextInput
        label={`File or folder on ${host}`}
        required
        maxLength={256}
        spellCheck={false}
        autoCapitalize="none"
        className="font-mono"
        placeholder="/srv/backup/*.dump"
        help="The whole path. In its last part, * stands for anything: D:\Backup\*.bak"
        value={draft.path}
        onChange={(e) => onChange({ ...draft, path: e.target.value })}
        error={fieldError(error, 'params.path')}
      />
      <TextInput label="Name" required maxLength={128} placeholder="Database backup" value={name} onChange={(e) => onName(e.target.value)} error={fieldError(error, 'name') ?? taken} />
      <fieldset>
        <legend className="text-sm font-medium">Warn when</legend>
        <ul className="mt-1 divide-y divide-line/60">
          <li className="flex min-h-13 items-center gap-3 py-2 text-sm">
            <input type="checkbox" checked disabled aria-label="it is not there" className="h-4 w-4 accent-brand" />
            <span className="flex-1">it is not there</span>
            <span className="text-muted">always</span>
          </li>
          {LEVELS.map(({ key, label, units }) => {
            const level = draft.levels[key]
            const wrong = level.on ? fieldError(error, `params.${key}`) : undefined
            return (
              <li key={key} className="py-2">
                <div className="flex min-h-9 flex-wrap items-center gap-x-3 gap-y-2 text-sm">
                  <label className={cx('flex flex-1 basis-60 items-center gap-3', !level.on && 'text-muted')}>
                    <input type="checkbox" checked={level.on} onChange={(e) => set(key, { on: e.target.checked })} className="h-4 w-4 accent-brand" />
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
                      onChange={(e) => set(key, { text: e.target.value })}
                      className={cx(BOX, 'w-20 text-right', wrong && 'border-crit')}
                    />
                    {units && (
                      <select aria-label={`Unit: ${label}`} disabled={!level.on} value={level.unit} onChange={(e) => set(key, { unit: e.target.value })} className={BOX}>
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
          })}
        </ul>
      </fieldset>
    </div>
  )
}
