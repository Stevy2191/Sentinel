import { fieldError } from '../api/field-error'
import { CircuitSelect } from '../latency/CircuitSelect'
import { Checkbox, Field, PasswordInput, Select, TextInput, cx } from '../ui'
import { applies, type FieldDef, type KindDef, type ParamDraft } from './kinds'

interface ServiceFieldsProps {
  def: KindDef
  value: ParamDraft
  onChange: (value: ParamDraft) => void
  secrets: Record<string, string>
  onSecrets: (value: Record<string, string>) => void
  /** Stored already; an empty box keeps them. */
  secretsSet?: string[]
  /** Of the last save, for messages at the fields. */
  error: unknown
}

/** One kind of check's settings. Empty boxes show the default they take. */
export function ServiceFields({ def, value, onChange, secrets, onSecrets, secretsSet = [], error }: ServiceFieldsProps) {
  const shown = def.fields.filter((f) => applies(def, value, f.when))
  const wrong = (f: FieldDef) => fieldError(error, `params.${f.key}`) ?? (f.type === 'headers' ? headerError(error) : undefined)
  const one = (f: FieldDef) => <One key={f.key} def={f} value={value[f.key] ?? ''} onChange={(v) => onChange({ ...value, [f.key]: v })} error={wrong(f)} />
  const fold = shown.filter((f) => f.advanced)
  const held = def.secrets?.filter((s) => applies(def, value, s.when)) ?? []
  const open = fold.some((f) => wrong(f) || value[f.key]) || held.length > 0
  return (
    <>
      <div className="grid gap-4 sm:grid-cols-2">{shown.filter((f) => !f.advanced).map(one)}</div>
      {fold.length > 0 && (
        <details open={open || undefined} className="rounded-lg border border-line px-4 py-3">
          <summary className="cursor-pointer text-sm font-medium">Advanced</summary>
          <div className="mt-4 grid gap-4 sm:grid-cols-2">
            {fold.map(one)}
            {held.map((s) => {
              const props = {
                label: s.label,
                value: secrets[s.key] ?? '',
                help: secretsSet.includes(s.key) ? 'Stored. Leave it empty to keep it.' : 'Stored encrypted and never shown again.',
                error: fieldError(error, `secrets.${s.key}`),
              }
              const set = (v: string) => onSecrets({ ...secrets, [s.key]: v })
              return s.area ? <Area key={s.key} {...props} onChange={set} /> : <PasswordInput key={s.key} {...props} autoComplete="off" onChange={(e) => set(e.target.value)} />
            })}
          </div>
        </details>
      )}
    </>
  )
}

/** The server names the header; the form has one box for all. */
function headerError(error: unknown): string | undefined {
  const fields = (error as { fields?: Record<string, string> } | null)?.fields ?? {}
  const key = Object.keys(fields).find((k) => k.startsWith('params.headers.'))
  return key && `${key.slice('params.headers.'.length)}: ${fields[key]}`
}

function One({ def, value, onChange, error }: { def: FieldDef; value: string; onChange: (v: string) => void; error?: string }) {
  switch (def.type) {
    case 'switch':
      return (
        <div className="self-center">
          <Checkbox label={def.label} help={error ?? def.about} checked={value ? value === 'true' : def.standard === true} onChange={(e) => onChange(String(e.target.checked))} />
        </div>
      )
    case 'select':
      return <Select label={def.label} help={def.about} error={error} value={value || String(def.standard)} onChange={(e) => onChange(e.target.value)} options={def.options ?? []} />
    case 'circuit':
      return <CircuitSelect label={def.label} help={def.about} error={error} value={value} onChange={onChange} />
    case 'lines':
    case 'headers':
    case 'area':
      return <Area label={def.label} help={def.about} error={error} value={value} placeholder={def.example} onChange={onChange} />
    default:
      return (
        <TextInput
          label={def.unit ? `${def.label} (${def.unit})` : def.label}
          help={def.about}
          error={error}
          required={def.required}
          inputMode={def.type === 'number' ? 'numeric' : undefined}
          placeholder={def.standard === undefined ? def.example : String(def.standard)}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      )
  }
}

interface AreaProps {
  label: string
  value: string
  onChange: (v: string) => void
  help?: string
  error?: string
  placeholder?: string
}

function Area({ label, value, onChange, help, error, placeholder }: AreaProps) {
  return (
    <Field label={label} help={help} error={error}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          rows={3}
          value={value}
          placeholder={placeholder}
          spellCheck={false}
          onChange={(e) => onChange(e.target.value)}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          className={cx('w-full rounded-md border bg-bg px-3 py-2 font-mono text-xs placeholder:text-muted/70', invalid ? 'border-crit' : 'border-line')}
        />
      )}
    </Field>
  )
}
