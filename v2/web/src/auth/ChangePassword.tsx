import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, PasswordInput } from '../ui'
import { NewPassword } from './NewPassword'
import { longEnough } from './password'

/** Changing your own password. Every other browser is signed out. */
export function ChangePassword({ username, onDone }: { username: string; onDone: () => void }) {
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const save = useMutation({
    mutationFn: () => api('POST', '/auth/password', { current_password: current, new_password: next }),
    onSuccess: onDone,
  })
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
      className="space-y-4"
    >
      <input type="text" name="username" autoComplete="username" value={username} readOnly hidden />
      <PasswordInput
        label="Current password"
        autoComplete="current-password"
        autoFocus
        value={current}
        onChange={(e) => setCurrent(e.target.value)}
        error={fieldError(save.error, 'current_password')}
      />
      <NewPassword label="New password" value={next} onChange={setNext} error={fieldError(save.error, 'new_password')} />
      <FormError error={save.error} shown={['current_password', 'new_password']} />
      <Button type="submit" variant="primary" className="w-full" busy={save.isPending} disabled={!current || !longEnough(next)}>
        Change the password
      </Button>
    </form>
  )
}
