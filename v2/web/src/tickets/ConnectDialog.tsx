import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Button, Modal, PasswordInput, Select, TextInput, useToast } from '../ui'
import { DATA_CENTERS, DESK, type Desk } from './desk'

/** Signs Sentinel in at Zoho with a Self Client. */
export function ConnectDialog({ desk, onClose }: { desk: Desk; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const [center, setCenter] = useState(desk.data_center ?? 'us')
  const [id, setId] = useState(desk.client_id ?? '')
  const [secret, setSecret] = useState('')
  const [code, setCode] = useState('')
  const save = useMutation({
    mutationFn: () => guard(() => api<Desk>('POST', '/ticketing/connect', { data_center: center, client_id: id.trim(), client_secret: secret.trim(), code: code.trim() })),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: 'Zoho Desk is connected' })
      await client.invalidateQueries({ queryKey: DESK })
      onClose()
    },
  })
  // Each data center has a console of its own.
  const zoho = /\((.+)\)/.exec(DATA_CENTERS.find((d) => d.value === center)?.label ?? '')?.[1] ?? 'zoho.com'
  const error = (field: string) => fieldError(save.error, field)
  return (
    <Modal
      open
      onClose={onClose}
      title="Connect Zoho Desk"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="connect-desk" busy={save.isPending}>
            Connect
          </Button>
        </>
      }
    >
      <form
        id="connect-desk"
        className="space-y-4"
        autoComplete="off"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <Select label="Data center" value={center} onChange={(e) => setCenter(e.target.value)} options={DATA_CENTERS} error={error('data_center')} />
        <ol className="list-decimal space-y-1 pl-5 text-sm">
          <li>
            Open{' '}
            <a href={`https://api-console.${zoho}/`} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
              Zoho’s API console <span aria-hidden>↗</span>
            </a>{' '}
            as an agent who may open and close tickets, and add a <strong>Self Client</strong>.
          </li>
          <li>
            Generate a code for 10 minutes with this scope:
            <code className="mt-1 block select-all break-all rounded-md border border-line bg-bg px-2 py-1.5 font-mono text-xs">{desk.scopes}</code>
          </li>
        </ol>
        <TextInput label="Client ID" required spellCheck={false} value={id} onChange={(e) => setId(e.target.value)} error={error('client_id')} />
        <PasswordInput label="Client secret" required autoComplete="new-password" value={secret} onChange={(e) => setSecret(e.target.value)} error={error('client_secret')} />
        <PasswordInput label="Code" required autoComplete="new-password" value={code} onChange={(e) => setCode(e.target.value)} error={error('code')} help="It works once." />
        <FormError error={save.error} shown={['data_center', 'client_id', 'client_secret', 'code']} />
      </form>
    </Modal>
  )
}
