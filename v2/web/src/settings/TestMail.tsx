import { useState } from 'react'
import { createPortal } from 'react-dom'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useMe } from '../auth/session'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput, useToast } from '../ui'

/** Sends a test email with the saved settings. In a portal, because the
 * button stands inside the page's own form. */
export function TestMail({ onClose }: { onClose: () => void }) {
  const toast = useToast()
  const guard = useStepUp()
  const [to, setTo] = useState(useMe().user.email ?? '')
  const send = useMutation({
    mutationFn: () => guard(() => api('POST', '/settings/test-mail', { to })),
    onSuccess: () => {
      onClose()
      toast.push({ kind: 'success', title: `The mail server took the test for ${to}`, detail: 'Look in the inbox, and in the junk folder.' })
    },
  })
  return createPortal(
    <Modal
      open
      onClose={onClose}
      title="Send a test email"
      description="It uses the saved settings: save your changes first."
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="test-mail" busy={send.isPending}>
            Send
          </Button>
        </>
      }
    >
      <form
        id="test-mail"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          // Portals pass events up to the page's form, which would save.
          e.stopPropagation()
          send.mutate()
        }}
      >
        <TextInput label="To" type="email" required value={to} onChange={(e) => setTo(e.target.value)} error={fieldError(send.error, 'to')} />
        <FormError error={send.error} shown={['to']} />
      </form>
    </Modal>,
    document.body,
  )
}
