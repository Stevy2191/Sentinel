import { useId, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes } from 'react'
import { cx } from './cx'

const CONTROL =
  'h-10 w-full rounded-md border bg-bg px-3 text-sm text-fg placeholder:text-muted/70 disabled:opacity-50'

interface FieldShellProps {
  label: string
  /** Plain-words help under the control. */
  help?: string
  error?: string
  required?: boolean
  children: (ids: { id: string; describedBy?: string; invalid: boolean }) => ReactNode
}

/** Label, control, help and error, wired together for screen readers. */
export function Field({ label, help, error, required, children }: FieldShellProps) {
  const id = useId()
  const helpId = help ? `${id}-help` : undefined
  const errorId = error ? `${id}-error` : undefined
  const describedBy = [errorId, helpId].filter(Boolean).join(' ') || undefined
  return (
    <div className="space-y-1.5">
      <label htmlFor={id} className="block text-sm font-medium text-fg">
        {label}
        {required && (
          <span className="ml-0.5 text-crit" aria-hidden>
            *
          </span>
        )}
      </label>
      {children({ id, describedBy, invalid: Boolean(error) })}
      {error && (
        <p id={errorId} className="text-sm text-crit">
          {error}
        </p>
      )}
      {help && (
        <p id={helpId} className="text-xs text-muted">
          {help}
        </p>
      )}
    </div>
  )
}

export interface TextInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id'> {
  label: string
  help?: string
  error?: string
}

export function TextInput({ label, help, error, required, className, ...rest }: TextInputProps) {
  return (
    <Field label={label} help={help} error={error} required={required}>
      {({ id, describedBy, invalid }) => (
        <input
          {...rest}
          id={id}
          required={required}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          className={cx(CONTROL, invalid ? 'border-crit' : 'border-line', className)}
        />
      )}
    </Field>
  )
}

export interface SelectProps extends Omit<SelectHTMLAttributes<HTMLSelectElement>, 'id'> {
  label: string
  help?: string
  error?: string
  options: Array<{ value: string; label: string }>
}

export function Select({ label, help, error, required, options, className, 'aria-describedby': alsoBy, ...rest }: SelectProps) {
  return (
    <Field label={label} help={help} error={error} required={required}>
      {({ id, describedBy, invalid }) => (
        <select
          {...rest}
          id={id}
          required={required}
          aria-invalid={invalid || undefined}
          aria-describedby={[describedBy, alsoBy].filter(Boolean).join(' ') || undefined}
          className={cx(CONTROL, invalid ? 'border-crit' : 'border-line', className)}
        >
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      )}
    </Field>
  )
}

export interface CheckboxProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'type'> {
  label: string
  help?: string
}

export function Checkbox({ label, help, className, ...rest }: CheckboxProps) {
  const id = useId()
  return (
    <div className={cx('flex items-start gap-3', className)}>
      <input
        {...rest}
        id={id}
        type="checkbox"
        aria-describedby={help ? `${id}-help` : undefined}
        className="mt-0.5 h-4 w-4 rounded border-line bg-bg accent-brand"
      />
      <div>
        <label htmlFor={id} className="text-sm font-medium text-fg">
          {label}
        </label>
        {help && (
          <p id={`${id}-help`} className="text-xs text-muted">
            {help}
          </p>
        )}
      </div>
    </div>
  )
}
