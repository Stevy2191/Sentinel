import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { ShownOnce } from '../feedback/ShownOnce'
import { Button, Modal, Select, TextInput } from '../ui'
import { SCOPES, type TokenScope } from './tokens'

/** Makes a token, then shows it this once. */
export function NewToken({ onClose }: { onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [name, setName] = useState('')
  const [scope, setScope] = useState<TokenScope>('read')
  const [days, setDays] = useState('90')
  const make = useMutation({
    mutationFn: () => guard(() => api<{ token: string }>('POST', '/tokens', { name, scope, expires_in_days: Number(days) })),
    onSuccess: () => client.invalidateQueries({ queryKey: ['tokens'] }),
    // The token is a secret: it goes when the dialog does.
    gcTime: 0,
  })
  if (make.data) {
    return (
      <ShownOnce title={`Your token for ${name}`} label="Token" secret={make.data.token} onClose={onClose}>
        Send it as <code className="font-mono">Authorization: Bearer …</code>
      </ShownOnce>
    )
  }
  return (
    <Modal
      open
      onClose={onClose}
      title="New token"
      description="For one script. It works as you, and never does more than you can."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="new-token" busy={make.isPending}>
            Make token
          </Button>
        </>
      }
    >
      <form
        id="new-token"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          make.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={64} placeholder="What uses it" value={name} onChange={(e) => setName(e.target.value)} error={fieldError(make.error, 'name')} />
        <fieldset className="space-y-2 text-sm">
          <legend className="mb-1 font-medium">What it may do</legend>
          {SCOPES.map((s) => (
            <label key={s.key} className="flex items-start gap-2">
              <input type="radio" name="scope" className="mt-0.5 h-4 w-4 accent-brand" checked={scope === s.key} onChange={() => setScope(s.key)} />
              <span>
                {s.name}
                <span className="block text-xs text-muted">{s.about}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <Select
          label="Works for"
          value={days}
          onChange={(e) => setDays(e.target.value)}
          error={fieldError(make.error, 'expires_in_days')}
          options={[
            { value: '7', label: '7 days' },
            { value: '30', label: '30 days' },
            { value: '90', label: '90 days' },
            { value: '180', label: '180 days' },
            { value: '365', label: '1 year' },
          ]}
        />
        <FormError error={make.error} shown={['name', 'expires_in_days']} />
      </form>
    </Modal>
  )
}
