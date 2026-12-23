import { PasswordInput } from '../ui'
import { MIN_PASSWORD } from './password'

export interface NewPasswordProps {
  value: string
  onChange: (value: string) => void
  error?: string
  label?: string
  autoFocus?: boolean
  required?: boolean
}

/** Choosing a password. The server has the last word on every rule. */
export function NewPassword({ value, onChange, error, label = 'Password', autoFocus, required }: NewPasswordProps) {
  const left = MIN_PASSWORD - [...value].length
  return (
    <PasswordInput
      label={label}
      autoComplete="new-password"
      required={required}
      autoFocus={autoFocus}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      error={error}
      help={
        value && left > 0
          ? `${left} more ${left === 1 ? 'character' : 'characters'} to go.`
          : value
            ? '✓ Long enough.'
            : `At least ${MIN_PASSWORD} characters. A short sentence works well.`
      }
    />
  )
}
