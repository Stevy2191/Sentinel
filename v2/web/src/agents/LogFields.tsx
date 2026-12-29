import { fieldError } from '../api/field-error'
import { Field, Select, TextInput } from '../ui'
import { LOG_TEXTS, holdOptions, type LogDraft } from './logs'

interface LogFieldsProps {
  /** Name of the host. */
  host: string
  name: string
  onName: (name: string) => void
  draft: LogDraft
  onChange: (draft: LogDraft) => void
  /** Of the last save. */
  error: unknown
  /** The name is taken. */
  taken?: string
}

/** Which log, and which lines are a problem. */
export function LogFields({ host, name, onName, draft, onChange, error, taken }: LogFieldsProps) {
  return (
    <div className="space-y-4">
      <TextInput
        label={`Log file on ${host}`}
        required
        maxLength={256}
        spellCheck={false}
        autoCapitalize="none"
        autoComplete="off"
        className="font-mono"
        placeholder="/var/log/nginx/error.log"
        help="With a date in its name: /srv/app/logs/app-*.log"
        value={draft.path}
        onChange={(e) => onChange({ ...draft, path: e.target.value })}
        error={fieldError(error, 'params.path')}
      />
      <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => onName(e.target.value)} error={fieldError(error, 'name') ?? taken} />
      {LOG_TEXTS.map(({ key, label, hint, placeholder }) => (
        <Field key={key} label={label} help={hint} error={fieldError(error, `params.${key}`)}>
          {({ id, describedBy, invalid }) => (
            <textarea
              id={id}
              aria-describedby={describedBy}
              aria-invalid={invalid || undefined}
              rows={2}
              spellCheck={false}
              value={draft[key]}
              onChange={(e) => onChange({ ...draft, [key]: e.target.value })}
              placeholder={placeholder}
              className="w-full resize-y rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70"
            />
          )}
        </Field>
      ))}
      <Select label="It stays a problem for" help="After the last such line. Then it is OK again by itself." value={String(draft.hold)} onChange={(e) => onChange({ ...draft, hold: Number(e.target.value) })} options={holdOptions(draft.hold)} error={fieldError(error, 'params.hold')} />
    </div>
  )
}
