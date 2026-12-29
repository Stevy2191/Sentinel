import { fieldError } from '../api/field-error'
import { TextInput } from '../ui'
import { LevelRow } from './LevelRow'
import { PROGRAM_LEVELS, nowRuns, useRunning, type ProgramDraft } from './programs'

interface ProgramFieldsProps {
  /** Its id and name. */
  host: { id: number; name: string }
  name: string
  onName: (name: string) => void
  draft: ProgramDraft
  onChange: (draft: ProgramDraft) => void
  /** Of the last save. */
  error: unknown
  /** The name is taken. */
  taken?: string
}

/** Which program, and when it is a problem. */
export function ProgramFields({ host, name, onName, draft, onChange, error, taken }: ProgramFieldsProps) {
  const running = useRunning(host.id)
  const typed = draft.program.trim()
  const now = running.data && typed ? nowRuns(running.data, typed) : running.isError ? 'The agent does not say what runs now. You can type a name all the same.' : 'Its name, without the folder. * stands for anything: php-fpm*'
  return (
    <div className="space-y-4">
      <TextInput
        label={`Program on ${host.name}`}
        required
        maxLength={100}
        spellCheck={false}
        autoCapitalize="none"
        autoComplete="off"
        className="font-mono"
        placeholder="nginx"
        list="running"
        help={now}
        value={draft.program}
        onChange={(e) => {
          // The program's name is a good one until somebody types another.
          if (name === draft.program) onName(e.target.value)
          onChange({ ...draft, program: e.target.value })
        }}
        error={fieldError(error, 'params.program')}
      />
      <datalist id="running">
        {running.data?.map((p) => (
          <option key={p.name} value={p.name} />
        ))}
      </datalist>
      <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => onName(e.target.value)} error={fieldError(error, 'name') ?? taken} />
      <fieldset>
        <legend className="text-sm font-medium">Warn when</legend>
        <ul className="mt-1 divide-y divide-line/60">
          <li className="flex min-h-13 items-center gap-3 py-2 text-sm">
            <input type="checkbox" checked disabled aria-label="it does not run" className="h-4 w-4 accent-brand" />
            <span className="flex-1">it does not run</span>
            <span className="text-muted">always</span>
          </li>
          {PROGRAM_LEVELS.map((d) => (
            <LevelRow key={d.key} def={d} level={draft.levels[d.key]} onChange={(level) => onChange({ ...draft, levels: { ...draft.levels, [d.key]: level } })} error={error} />
          ))}
        </ul>
      </fieldset>
    </div>
  )
}
