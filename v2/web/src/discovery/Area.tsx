import { Field, cx } from '../ui'

interface AreaProps {
  label: string
  value: string
  onChange: (v: string) => void
  error?: string
  help?: string
  placeholder?: string
  rows: number
  required?: boolean
}

/** Ranges, one on each line. */
export function Area({ label, value, onChange, error, help, placeholder, rows, required }: AreaProps) {
  return (
    <Field label={label} error={error} help={help} required={required}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          aria-describedby={describedBy}
          aria-invalid={invalid || undefined}
          required={required}
          rows={rows}
          spellCheck={false}
          placeholder={placeholder}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className={cx('w-full rounded-md border bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70', invalid ? 'border-crit' : 'border-line')}
        />
      )}
    </Field>
  )
}
