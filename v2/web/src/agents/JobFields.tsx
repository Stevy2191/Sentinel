import { fieldError } from '../api/field-error'
import { Select, TextInput } from '../ui'
import { LevelRow } from './LevelRow'
import { LATE, jobText, type Job, type JobDraft } from './jobs'

interface JobFieldsProps {
  /** Name of the host. */
  host: string
  jobs: Job[]
  name: string
  onName: (name: string) => void
  draft: JobDraft
  onChange: (draft: JobDraft) => void
  /** Of the last save. */
  error: unknown
  /** The name is taken. */
  taken?: string
}

/** Which job, and when it is a problem. */
export function JobFields({ host, jobs, name, onName, draft, onChange, error, taken }: JobFieldsProps) {
  const now = jobs.find((j) => j.name === draft.job)
  // One that is gone stays chosen until somebody takes another.
  const names = draft.job && !now ? [draft.job, ...jobs.map((j) => j.name)] : jobs.map((j) => j.name)
  const row = (text: string) => (
    <li className="flex min-h-13 items-center gap-3 py-2 text-sm">
      <input type="checkbox" checked disabled aria-label={text} className="h-4 w-4 accent-brand" />
      <span className="flex-1">{text}</span>
      <span className="text-muted">always</span>
    </li>
  )
  return (
    <div className="space-y-4">
      <Select
        label={`Job on ${host}`}
        required
        value={draft.job}
        onChange={(e) => {
          // The job's name is a good one until somebody types another.
          if (name === draft.job) onName(e.target.value)
          onChange({ ...draft, job: e.target.value })
        }}
        options={[{ value: '', label: 'Choose one' }, ...names.map((n) => ({ value: n, label: n }))]}
        help={now && `Now: ${jobText(now)}`}
        error={fieldError(error, 'params.job')}
      />
      <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => onName(e.target.value)} error={fieldError(error, 'name') ?? taken} />
      <fieldset>
        <legend className="text-sm font-medium">Warn when</legend>
        <ul className="mt-1 divide-y divide-line/60">
          {row('its last run failed')}
          {row('its timer is turned off')}
          <LevelRow def={LATE} level={draft.late} onChange={(late) => onChange({ ...draft, late })} error={error} />
        </ul>
      </fieldset>
    </div>
  )
}
