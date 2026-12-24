import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput, useToast } from '../ui'
import { CHANNEL_KINDS } from './channels'
import type { Channel } from './media'

interface Props {
  channel: Channel
  /** Its settings have changes that are not saved: a test would not use them. */
  unsaved?: boolean
  size?: 'sm'
}

/** Sends a test. A channel for people only asks where to. */
export function TestChannel({ channel: c, unsaved = false, size }: Props) {
  const toast = useToast()
  const [asking, setAsking] = useState(false)
  const [to, setTo] = useState('')
  const test = useMutation({
    mutationFn: (address: string | null) => api('POST', `/alert-channels/${c.id}/test`, address === null ? {} : { to: address }),
    onSuccess: () => {
      setAsking(false)
      toast.push({ kind: 'success', title: 'Test message on its way', detail: 'The delivery log says what came of it.' })
    },
    onError: (e, address) => {
      if (address === null) toast.push({ kind: 'error', title: 'Could not send a test', detail: e.message })
    },
  })
  const person = CHANNEL_KINDS[c.kind]?.person
  return (
    <>
      <Button size={size} aria-label={`Send a test over ${c.name}`} title={unsaved ? 'Save your changes first' : undefined} disabled={unsaved} busy={test.isPending && !asking} onClick={() => (c.shared ? test.mutate(null) : setAsking(true))}>
        Send test
      </Button>
      <Modal
        open={asking}
        onClose={() => setAsking(false)}
        title={`Test ${c.name}`}
        size="sm"
        footer={
          <>
            <Button onClick={() => setAsking(false)}>Cancel</Button>
            <Button variant="primary" type="submit" form="test-channel" busy={test.isPending}>
              Send
            </Button>
          </>
        }
      >
        <form
          id="test-channel"
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault()
            test.mutate(to)
          }}
        >
          <TextInput label={person?.label ?? 'Send to'} placeholder={person?.placeholder} type={c.kind === 'email' ? 'email' : 'text'} required maxLength={320} value={to} onChange={(e) => setTo(e.target.value)} error={fieldError(test.error, 'to')} />
          <FormError error={test.error} shown={['to']} />
        </form>
      </Modal>
    </>
  )
}
