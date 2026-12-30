import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { ShownOnce } from '../feedback/ShownOnce'
import { Button, Modal, Select, TextInput } from '../ui'

const MAY = [
  { value: 'assistant', label: 'Look, test and propose' },
  { value: 'read', label: 'Only look' },
]

/** Makes the token that an assistant signs in with, and shows how. */
export function Connect({ address, onClose }: { address: string; onClose: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState('Claude')
  const [scope, setScope] = useState('assistant')
  const make = useMutation({
    mutationFn: () => api<{ token: string }>('POST', '/tokens', { name, scope, expires_in_days: 90 }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['tokens'] }),
    gcTime: 0,
  })
  if (make.data) {
    return (
      <ShownOnce title={`Connect ${name}`} label="Command" secret={`claude mcp add --transport http sentinel ${address} --header "Authorization: Bearer ${make.data.token}"`} onClose={onClose}>
        For Claude Code: run this on your computer. Other apps ask for the address and the header by themselves. It works for 90 days.
      </ShownOnce>
    )
  }
  return (
    <Modal
      open
      onClose={onClose}
      title="Connect an assistant"
      description="It works as you, and never sees more than you do."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="connect-assistant" busy={make.isPending}>
            Connect
          </Button>
        </>
      }
    >
      <form
        id="connect-assistant"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          make.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(make.error, 'name')} />
        <Select label="It may" value={scope} onChange={(e) => setScope(e.target.value)} options={MAY} />
        <FormError error={make.error} shown={['name']} />
      </form>
    </Modal>
  )
}
