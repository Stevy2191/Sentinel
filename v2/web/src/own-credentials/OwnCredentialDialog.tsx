import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { PrivateKey } from '../credentials/PrivateKey'
import { TestCredential } from '../credentials/TestCredential'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Modal, PasswordInput, Select, TextInput, useToast } from '../ui'
import { ownDraft, ownInput, type OwnCredential, type OwnDraft } from './own'

/** One of your own credentials, or a new one. */
export function OwnCredentialDialog({ credential, onClose }: { credential?: OwnCredential; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const toast = useToast()
  const [draft, setDraft] = useState(() => ownDraft(credential))
  const set = (part: Partial<OwnDraft>) => setDraft((d) => ({ ...d, ...part }))
  const input = ownInput(draft)
  const dirty = JSON.stringify(input) !== JSON.stringify(ownInput(ownDraft(credential)))
  const save = useMutation({
    mutationFn: () => guard(() => (credential ? api('PUT', `/own-credentials/${credential.id}`, input) : api('POST', '/own-credentials', input))),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: 'Credential saved' })
      await client.invalidateQueries({ queryKey: ['own-credentials'] })
      // Your own make more devices ready to ask from.
      void client.invalidateQueries({ queryKey: ['tools', 'places'] })
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const secret = (key: 'password' | 'enable_password', label: string) => {
    const saved = credential?.secrets_set.includes(key) ?? false
    return <PasswordInput label={label} autoComplete="off" required={!saved} placeholder={saved ? 'Saved, hidden' : undefined} maxLength={255} value={draft[key]} onChange={(e) => set({ [key]: e.target.value })} error={error(key)} />
  }
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={credential ? credential.name : 'New credential, only for you'}
      description="For devices that Sentinel signs in to over SSH."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="own-credential" busy={save.isPending} disabled={!dirty}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="own-credential"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <FormError error={save.error} shown={['name', 'user', 'password', 'private_key', 'enable_password']} />
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Name" required maxLength={64} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
          <TextInput label="User" required maxLength={64} autoComplete="off" spellCheck={false} value={draft.user} onChange={(e) => set({ user: e.target.value })} error={error('user')} />
          <Select label="Signs in with" value={draft.by} onChange={(e) => set({ by: e.target.value === 'key' ? 'key' : 'password' })} options={[{ value: 'password', label: 'A password' }, { value: 'key', label: 'A private key' }]} />
          {draft.by === 'password' ? secret('password', 'Password') : <PrivateKey saved={credential} value={draft.private_key} onChange={(private_key) => set({ private_key })} error={error('private_key')} />}
        </div>
        <Checkbox label="The device asks for an enable password" checked={draft.enable} onChange={(e) => set({ enable: e.target.checked })} />
        {draft.enable && <div className="sm:w-1/2 sm:pr-2">{secret('enable_password', 'Enable password')}</div>}
      </form>
      <fieldset className="mt-4 border-t border-line pt-4">
        <legend className="float-left mb-2 w-full text-sm font-medium">Test on a host</legend>
        <div className="clear-both">
          <TestCredential own saved={credential?.id} input={dirty ? input : undefined} />
        </div>
      </fieldset>
      <p className="mt-4 text-xs text-muted">The nightly config backup cannot use it, because it runs while you are away. That needs a shared one under Configure &gt; Credentials.</p>
    </Modal>
  )
}
