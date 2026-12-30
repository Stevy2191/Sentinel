import { useState } from 'react'
import { Link } from 'react-router'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { NewPassword } from '../auth/NewPassword'
import { longEnough } from '../auth/password'
import { useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Button, Checkbox, Modal, TextInput, useToast } from '../ui'
import { accessBody, accessProblem, sameIds, type AccessDraft, type Person, type Role } from './access'
import { AccessFields } from './AccessFields'
import { Confirm } from '../feedback/Confirm'

interface EditPersonProps {
  person: Person
  roles: Role[]
  onClose: () => void
  onPassword: () => void
  onSecondStep: () => void
}

/** Why Active Directory keeps someone out. */
const OUT: Record<NonNullable<Person['directory_out']>, string> = {
  disabled: 'Their account is turned off in Active Directory.',
  expired: 'Their account has expired in Active Directory.',
  gone: 'Their account is no longer in Active Directory.',
  no_group: 'They are in no Active Directory group that gives access.',
}

/** Someone's details, roles and sites, and help when they cannot sign in. */
export function EditPerson({ person, roles, onClose, onPassword, onSecondStep }: EditPersonProps) {
  const client = useQueryClient()
  const folders = useFolders()
  const own = useMe().user.id === person.id
  const local = person.source === 'local'
  const [name, setName] = useState(person.display_name)
  const [email, setEmail] = useState(person.email ?? '')
  const [disabled, setDisabled] = useState(person.disabled)
  const [secondStep, setSecondStep] = useState(person.second_step_required)
  const [access, setAccess] = useState<AccessDraft>({ roles: person.roles.map((r) => r.id), scope: person.scope.length > 0 ? person.scope.map((s) => s.id) : null })
  const [tried, setTried] = useState(false)
  const problem = accessProblem(access, roles)
  const wanted = accessBody(access, roles, folders.data ?? [])
  const newAccess =
    local &&
    (!sameIds(
      wanted.role_ids,
      person.roles.map((r) => r.id),
    ) ||
    !sameIds(
      wanted.scope,
      person.scope.map((s) => s.id),
    ))
  const save = useMutation({
    mutationFn: async () => {
      if (name !== person.display_name || email !== (person.email ?? '') || disabled !== person.disabled || secondStep !== person.second_step_required)
        await api('PUT', `/users/${person.id}`, { display_name: name, email, disabled, ...(local && { second_step_required: secondStep }) })
      if (newAccess) await api('PUT', `/users/${person.id}/access`, wanted)
    },
    onSuccess: async () => {
      // Changing one's own access ends one's session: the page then asks to sign in.
      await client.invalidateQueries()
      onClose()
    },
  })
  const askSecondStep = local && (
    <Checkbox
      label="Ask for a second step"
      help={secondStep ? 'After the password: a code from an authenticator app, or a passkey.' : 'Off: the password alone signs in.'}
      checked={secondStep}
      onChange={(e) => setSecondStep(e.target.checked)}
    />
  )
  return (
    <Modal
      open
      onClose={onClose}
      title={`Edit ${person.display_name || person.username}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="edit-person" busy={save.isPending} disabled={!folders.data}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="edit-person"
        className="space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          setTried(true)
          if (!problem || !local) save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Full name" disabled={!local} maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'display_name')} />
          <TextInput label="Email" type="email" disabled={!local} value={email} onChange={(e) => setEmail(e.target.value)} error={fieldError(save.error, 'email')} />
        </div>
        {!local ? (
          <p className="text-sm">
            Their roles and sites come from their {person.source === 'ad' ? 'Active Directory' : 'Microsoft'} groups, under <Link to="/admin/auth" className="text-brand hover:underline">Authentication</Link>.
          </p>
        ) : (
          <AccessFields value={access} onChange={setAccess} roles={roles} problem={tried ? problem : undefined} />
        )}
        {newAccess && <p className="text-sm text-muted">{own ? 'You' : 'They'} will have to sign in again.</p>}
        <section aria-labelledby="signing-in" className="space-y-3 border-t border-line pt-4 text-sm">
          <h3 id="signing-in" className="font-medium">
            Signing in
          </h3>
          {own ? (
            <>
              <p className="text-muted">
                Change your own password, authenticator app and passkeys on <Link to="/profile" className="text-brand hover:underline">your profile</Link>.
              </p>
              {askSecondStep}
            </>
          ) : (
            <>
              {person.directory_out && <p>{OUT[person.directory_out]}</p>}
              {person.locked && <p>Too many wrong passwords or codes: locked for a few minutes. A new password ends it now.</p>}
              <div className="flex flex-wrap gap-2">
                {local && (
                  <Button size="sm" onClick={onPassword}>
                    New password…
                  </Button>
                )}
                {person.mfa && (
                  <Button size="sm" onClick={onSecondStep}>
                    Lost their second step…
                  </Button>
                )}
              </div>
              {askSecondStep}
              <Checkbox label="Turned off" help="They are signed out and cannot sign in. Their history stays." checked={disabled} onChange={(e) => setDisabled(e.target.checked)} />
            </>
          )}
        </section>
        <FormError error={save.error} shown={['display_name', 'email']} />
      </form>
    </Modal>
  )
}

/** A new first password for someone. */
export function PasswordDialog({ person, onClose }: { person: Person; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [password, setPassword] = useState('')
  const save = useMutation({
    mutationFn: () => api('POST', `/users/${person.id}/password`, { password }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['users'] })
      onClose()
      toast.push({ kind: 'success', title: `${person.username} has a new password` })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`New password for ${person.display_name || person.username}`}
      description="They are signed out everywhere, and pick their own when they next sign in."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="new-password" busy={save.isPending} disabled={!longEnough(password)}>
            Set password
          </Button>
        </>
      }
    >
      <form
        id="new-password"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <NewPassword label="New password" required autoFocus value={password} onChange={setPassword} error={fieldError(save.error, 'password')} />
        <FormError error={save.error} shown={['password']} />
      </form>
    </Modal>
  )
}

export function DeletePerson({ person, onClose }: { person: Person; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/users/${person.id}`),
    onSuccess: async () => {
      await Promise.all(['users', 'roles'].map((key) => client.invalidateQueries({ queryKey: [key] })))
      onClose()
      toast.push({ kind: 'success', title: `${person.username} is deleted` })
    },
  })
  return (
    <Confirm title={`Delete ${person.display_name || person.username}?`} action="Delete person" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
      Their account, passkeys, API tokens and access are removed, and someone else can have the user name {person.username}. The audit log still shows what they did. This cannot be undone.
    </Confirm>
  )
}

export function SecondStepDialog({ person, onClose }: { person: Person; onClose: () => void }) {
  const client = useQueryClient()
  const reset = useMutation({
    mutationFn: () => api('POST', `/users/${person.id}/second-step/reset`),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['users'] })
      onClose()
    },
  })
  return (
    <Confirm title="Remove their second step?" action="Remove it" busy={reset.isPending} error={reset.error} onConfirm={() => reset.mutate()} onClose={onClose}>
      {person.display_name || person.username} loses their authenticator app, passkeys and recovery codes, and is signed out.
      {person.second_step_required && ' They set up a new one at the next sign-in. Until then their password alone gets in, so make sure it is really them asking.'}
    </Confirm>
  )
}
