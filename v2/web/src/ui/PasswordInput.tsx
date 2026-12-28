import { useState, type InputHTMLAttributes } from 'react'
import { cx } from './cx'
import { Field } from './Field'

export interface PasswordInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'type'> {
  label: string
  help?: string
  error?: string
  /** `current-password` or `new-password` for a person's own password. `off`
   * for the secrets of other things: password managers would offer to save
   * those over the person's password for Sentinel. */
  autoComplete: 'current-password' | 'new-password' | 'off'
}

/** Dots without a password field, where the browser can do that. */
const DOTS = typeof CSS !== 'undefined' && CSS.supports('-webkit-text-security', 'disc')
/** For password managers that look at every field. */
const NOT_A_LOGIN = { 'data-bwignore': 'true', 'data-1p-ignore': 'true', 'data-lpignore': 'true', 'data-form-type': 'other' }

/** A password field that can show what was typed. */
export function PasswordInput({ label, help, error, required, className, ...rest }: PasswordInputProps) {
  const [shown, setShown] = useState(false)
  const other = rest.autoComplete === 'off'
  return (
    <Field label={label} help={help} error={error} required={required}>
      {({ id, describedBy, invalid }) => (
        <div className="relative">
          <input
            {...rest}
            {...(other ? NOT_A_LOGIN : {})}
            id={id}
            type={shown || (other && DOTS) ? 'text' : 'password'}
            required={required}
            aria-invalid={invalid || undefined}
            aria-describedby={describedBy}
            autoCapitalize="none"
            spellCheck={false}
            className={cx('h-10 w-full rounded-md border bg-bg pl-3 pr-16 text-sm text-fg', invalid ? 'border-crit' : 'border-line', other && !shown && '[-webkit-text-security:disc]', className)}
          />
          <button
            type="button"
            onClick={() => setShown((s) => !s)}
            aria-label={shown ? 'Hide the password' : 'Show the password'}
            className="absolute inset-y-0 right-0 rounded-r-md px-3 text-xs text-muted hover:text-fg"
          >
            {shown ? 'Hide' : 'Show'}
          </button>
        </div>
      )}
    </Field>
  )
}
