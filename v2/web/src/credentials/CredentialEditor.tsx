import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { Choose } from '../alerts/Choose'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Checkbox, Field, PasswordInput, Select, TextInput, useToast } from '../ui'
import { useHostGroups } from '../users/access'
import { AUTH, KINDS, PRIVACY, credentialDraft, credentialInput, secretsOf, type Credential, type CredentialDraft, type Secret } from './credentials'
import { TestCredential } from './TestCredential'

const SECRETS: Record<Secret, string> = { community: 'Community', auth_password: 'Auth password', privacy_password: 'Privacy password', password: 'Password', private_key: 'Private key', enable_password: 'Enable password' }

interface Props {
  /** Undefined: a new one. */
  credential?: Credential
  onSaved: (id: number) => void
  onGone: () => void
  /** The dialog has the title, and a device to try it on. */
  inDialog?: boolean
}

/** A credential, or a new one. Its secrets go in and never come out. */
export function CredentialEditor({ credential, onSaved, onGone, inDialog }: Props) {
  const client = useQueryClient()
  const guard = useStepUp()
  const toast = useToast()
  const [start, setStart] = useState(() => credentialDraft(credential))
  const [draft, setDraft] = useState(start)
  const [deleting, setDeleting] = useState(false)
  const set = (part: Partial<CredentialDraft>) => setDraft((d) => ({ ...d, ...part }))
  const input = credentialInput(draft)
  const dirty = JSON.stringify(input) !== JSON.stringify(credentialInput(start))
  const save = useMutation({
    mutationFn: () => guard(() => (credential ? api<Credential>('PUT', `/credentials/${credential.id}`, input) : api<Credential>('POST', '/credentials', input))),
    onSuccess: async (saved) => {
      const now = credentialDraft(saved)
      setStart(now)
      setDraft(now)
      toast.push({ kind: 'success', title: 'Credential saved' })
      await client.invalidateQueries({ queryKey: ['credentials'] })
      if (!credential) onSaved(saved.id)
    },
  })
  const remove = useMutation({
    mutationFn: () => guard(() => api('DELETE', `/credentials/${credential?.id}`)),
    onSuccess: async () => {
      setStart(draft)
      onGone()
      await client.invalidateQueries({ queryKey: ['credentials'] })
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const secrets = secretsOf(draft)
  const secretField = (key: Secret) => {
    const saved = credential?.secrets_set.includes(key) ?? false
    return (
      <PasswordInput
        key={key}
        label={SECRETS[key]}
        autoComplete="off"
        required={!saved}
        placeholder={saved ? 'Saved, hidden' : undefined}
        minLength={key.endsWith('y_password') || key === 'auth_password' ? 8 : undefined}
        maxLength={255}
        value={draft.secrets[key]}
        onChange={(e) => set({ secrets: { ...draft.secrets, [key]: e.target.value } })}
        error={error(key)}
      />
    )
  }
  return (
    <form
      aria-label={credential ? credential.name : 'New credential'}
      className={inDialog ? 'space-y-4' : 'max-w-4xl space-y-4 rounded-xl border border-line bg-surface p-5'}
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        {inDialog ? <span className="flex-1" /> : <h2 className="min-w-0 flex-1 break-words text-lg font-semibold">{credential ? credential.name : 'New credential'}</h2>}
        {credential && <Button onClick={() => setDeleting(true)}>Delete…</Button>}
        <Button disabled={save.isPending} onClick={onGone}>
          Close
        </Button>
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!dirty && credential !== undefined}>
          Save
        </Button>
      </div>
      {credential?.used_by.length === 0 && (
        <p className="text-sm">
          No host uses it yet. Choose it under {credential.kind === 'ssh' ? 'SSH' : 'SNMP'} credentials in{' '}
          <Link to="/config/folders" className="text-brand hover:underline">
            Folders and sites
          </Link>
          .
        </p>
      )}
      <FormError error={save.error} shown={['name', 'kind', 'user', 'auth', 'privacy', 'folders', 'host_groups', ...secrets]} />
      <div className="grid gap-4 sm:grid-cols-2">
        <TextInput label="Name" required maxLength={64} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
        <Select label="Kind" value={draft.kind} onChange={(e) => set({ kind: e.target.value })} options={KINDS} error={error('kind')} />
        {draft.kind === 'snmp_v3' ? (
          <>
            <TextInput label="User" required maxLength={32} autoComplete="off" spellCheck={false} value={draft.user} onChange={(e) => set({ user: e.target.value })} error={error('user')} />
            <div className="hidden sm:block" />
            <Select label="Auth" value={draft.auth} onChange={(e) => set({ auth: e.target.value })} options={AUTH} error={error('auth')} />
            {secretField('auth_password')}
            <Select label="Privacy" value={draft.privacy} onChange={(e) => set({ privacy: e.target.value })} options={PRIVACY} error={error('privacy')} />
            {draft.privacy !== 'none' && secretField('privacy_password')}
          </>
        ) : draft.kind === 'ssh' ? (
          <>
            <TextInput label="User" required maxLength={64} autoComplete="off" spellCheck={false} value={draft.user} onChange={(e) => set({ user: e.target.value })} error={error('user')} />
            <Select label="Signs in with" value={draft.by} onChange={(e) => set({ by: e.target.value === 'key' ? 'key' : 'password' })} options={[{ value: 'password', label: 'A password' }, { value: 'key', label: 'A private key' }]} />
            {draft.by === 'password' ? secretField('password') : <PrivateKey saved={credential} value={draft.secrets.private_key} onChange={(private_key) => set({ secrets: { ...draft.secrets, private_key } })} error={error('private_key')} />}
            <div className="space-y-3">
              <Checkbox label="The device asks for an enable password" checked={draft.enable} onChange={(e) => set({ enable: e.target.checked })} />
              {draft.enable && secretField('enable_password')}
            </div>
          </>
        ) : (
          secretField('community')
        )}
      </div>
      <Places draft={draft} onChange={set} error={error('folders') ?? error('host_groups')} />
      {!inDialog && (
        <fieldset className="border-t border-line pt-4">
          <legend className="float-left mb-2 w-full text-sm font-medium">Test on a host</legend>
          <div className="clear-both">
            <TestCredential saved={credential} input={dirty || !credential ? input : undefined} />
          </div>
        </fieldset>
      )}
      {deleting && (
        <Confirm title={`Delete ${credential?.name}?`} action="Delete" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setDeleting(false)}>
          Its secrets are gone for good.
        </Confirm>
      )}
      <UnsavedGuard dirty={dirty} query />
    </form>
  )
}

/** A key in the form of a file: too long for one line. */
function PrivateKey({ saved, value, onChange, error }: { saved?: Credential; value: string; onChange: (key: string) => void; error?: string }) {
  const has = saved?.secrets_set.includes('private_key') ?? false
  return (
    <div className="space-y-2">
      <Field label="Private key" required={!has} error={error}>
        {({ id, describedBy, invalid }) => (
          <textarea id={id} rows={4} spellCheck={false} autoComplete="off" required={!has} aria-invalid={invalid || undefined} aria-describedby={describedBy} value={value} onChange={(e) => onChange(e.target.value)} placeholder={has ? 'Saved, hidden' : '-----BEGIN OPENSSH PRIVATE KEY-----'} className="w-full resize-none rounded-md border border-line bg-bg px-3 py-2 font-mono text-xs placeholder:text-muted/70" />
        )}
      </Field>
      {saved?.public_key && value === '' && <p className="break-all font-mono text-xs text-muted">{saved.public_key}</p>}
    </div>
  )
}

/** Where it may be sent at all. */
function Places({ draft, onChange, error }: { draft: CredentialDraft; onChange: (part: Partial<CredentialDraft>) => void; error?: string }) {
  const folders = useFolders()
  const groups = useHostGroups()
  const row = (x: { id: number; name: string }) => ({ key: String(x.id), id: x.id, name: x.name })
  const folderRows = folders.data?.map((f) => row({ id: f.id, name: folderPath(f) }))
  const groupRows = groups.data?.map(row)
  const chosen = (ids: number[], rows = [] as Array<ReturnType<typeof row>>) => ids.map((id) => rows.find((r) => r.id === id) ?? row({ id, name: '…' }))
  return (
    <fieldset>
      <legend className="mb-1.5 text-sm font-medium">May be used in</legend>
      <div className="flex flex-wrap gap-2">
        <Choose title="Folders and sites" none="No folders" picked={chosen(draft.folders, folderRows)} rows={folderRows} error={folders.error} onChange={(p) => onChange({ folders: p.map((x) => x.id) })} />
        <Choose title="Host groups" none="No host groups" picked={chosen(draft.host_groups, groupRows)} rows={groupRows} error={groups.error} onChange={(p) => onChange({ host_groups: p.map((x) => x.id) })} />
      </div>
      {error && <p className="mt-1.5 text-sm text-crit">{error}</p>}
      <p className="mt-1.5 text-xs text-muted">It is never sent to a host anywhere else.</p>
    </fieldset>
  )
}
