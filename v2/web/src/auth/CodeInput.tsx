import type { InputHTMLAttributes } from 'react'
import { TextInput } from '../ui'

export interface CodeInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'id' | 'onChange' | 'value'> {
  value: string
  onChange: (value: string) => void
  error?: string
  label?: string
}

/** The 6-digit code from an authenticator app. */
export function CodeInput({ value, onChange, label = 'Code from your authenticator app', ...rest }: CodeInputProps) {
  return (
    <TextInput
      {...rest}
      label={label}
      value={value}
      // People paste "123 456".
      onChange={(e) => onChange(e.target.value.replace(/\D/g, '').slice(0, 6))}
      inputMode="numeric"
      // Password managers offer the code here: they look for these two.
      name="totp"
      autoComplete="one-time-code"
      placeholder="123456"
      className="font-mono tracking-widest"
    />
  )
}
