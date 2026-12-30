import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { ShownOnce } from '../feedback/ShownOnce'
import { Button, Modal, Select, TextInput } from '../ui'
import { ASSISTANTS_KEY, MAY } from './assistants'

/** How an assistant connects with its new key. */
export function ConnectCommand({ name, address, secret, onClose }: { name: string; address: string; secret: string; onClose: () => void }) {
  return (
    <ShownOnce title={`Connect ${name}`} label="Command" secret={`claude mcp add --transport http sentinel ${address} --header "Authorization: Bearer ${secret}"`} onClose={onClose}>
      For Claude Code: run this on your computer. Other apps ask for the address and the header by themselves.
    </ShownOnce>
  )
}

/** Adds an assistant with its own key, and shows how it connects. */
export function Connect({ address, onClose }: { address: string; onClose: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState('Claude')
  const [may, setMay] = useState('look')
  const make = useMutation({
    mutationFn: () => api<{ key: string }>('POST', '/assistants', { name, may_propose: may === 'propose' }),
    onSuccess: () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY }),
    gcTime: 0,
  })
  if (make.data) return <ConnectCommand name={name} address={address} secret={make.data.key} onClose={onClose} />
  return (
    <Modal
      open
      onClose={onClose}
      title="Connect an assistant"
      description="It gets its own key, not your account."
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
        <Select label="It may" value={may} onChange={(e) => setMay(e.target.value)} options={MAY} />
        <FormError error={make.error} shown={['name']} />
      </form>
    </Modal>
  )
}
