import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { NewPassword } from '../auth/NewPassword'
import { longEnough } from '../auth/password'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Button, Modal, TextInput, useToast } from '../ui'
import { accessBody, accessProblem, type AccessDraft, type Role } from './access'
import { AccessFields } from './AccessFields'

const FIELDS = ['username', 'display_name', 'email', 'password']

/** A new local account: with a first password, or by a link in an email. */
export function AddPerson({ roles, onClose }: { roles: Role[]; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const folders = useFolders()
  const [how, setHow] = useState<'password' | 'invite'>('password')
  const [username, setUsername] = useState('')
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [access, setAccess] = useState<AccessDraft>(() => ({ roles: roles.filter((r) => r.built_in && r.permissions.length === 0).map((r) => r.id), scope: null }))
  const [tried, setTried] = useState(false)
  const problem = accessProblem(access, roles)
  const add = useMutation({
    mutationFn: () => {
      const person = { username, display_name: name, email, ...accessBody(access, roles, folders.data ?? []) }
      return guard(() => (how === 'invite' ? api('POST', '/users/invitations', person) : api('POST', '/users', { ...person, password })))
    },
    onSuccess: async () => {
      await Promise.all([client.invalidateQueries({ queryKey: ['users'] }), client.invalidateQueries({ queryKey: ['invitations'] }), client.invalidateQueries({ queryKey: ['roles'] })])
      onClose()
      toast.push({ kind: 'success', title: how === 'invite' ? `Invitation sent to ${email}` : `${username} can sign in now` })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Add a person"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="add-person" busy={add.isPending} disabled={!folders.data || (how === 'password' && !longEnough(password))}>
            {how === 'invite' ? 'Send invitation' : 'Add person'}
          </Button>
        </>
      }
    >
      <form
        id="add-person"
        className="space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          setTried(true)
          if (!problem) add.mutate()
        }}
      >
        <fieldset className="space-y-2 text-sm">
          <legend className="mb-1 font-medium">How they get in</legend>
          <label className="flex items-center gap-2">
            <input type="radio" name="how" className="h-4 w-4 accent-brand" checked={how === 'password'} onChange={() => setHow('password')} />
            You set a first password and tell them
          </label>
          <label className="flex items-center gap-2">
            <input type="radio" name="how" className="h-4 w-4 accent-brand" checked={how === 'invite'} onChange={() => setHow('invite')} />
            Email them a link (needs mail set up)
          </label>
        </fieldset>
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="User name" required autoComplete="off" maxLength={64} value={username} onChange={(e) => setUsername(e.target.value)} error={fieldError(add.error, 'username')} />
          <TextInput label="Full name" autoComplete="off" maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(add.error, 'display_name')} />
        </div>
        <TextInput
          label="Email"
          type="email"
          autoComplete="off"
          required={how === 'invite'}
          help={how === 'invite' ? 'The link works once.' : 'Optional. Used when they forget their password.'}
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          error={fieldError(add.error, 'email')}
        />
        {how === 'password' && (
          <div className="space-y-1">
            <NewPassword label="First password" required value={password} onChange={setPassword} error={fieldError(add.error, 'password')} />
            <p className="text-sm text-muted">They pick their own when they first sign in.</p>
          </div>
        )}
        <AccessFields value={access} onChange={setAccess} roles={roles} problem={tried ? problem : undefined} />
        <FormError error={add.error} shown={FIELDS} />
      </form>
    </Modal>
  )
}
