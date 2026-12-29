import { fieldError } from '../api/field-error'
import { TextInput } from '../ui'
import { LevelRow } from './LevelRow'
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

/** Which file or folder, and when it is a problem. */
export function FileFields({ host, name, onName, draft, onChange, error, taken }: FileFieldsProps) {
  const set = (key: LevelKey, level: Level) => onChange({ ...draft, levels: { ...draft.levels, [key]: level } })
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
          {LEVELS.map((d) => (
            <LevelRow key={d.key} def={d} level={draft.levels[d.key]} onChange={(level) => set(d.key, level)} error={error} />
          ))}
        </ul>
      </fieldset>
    </div>
  )
}
