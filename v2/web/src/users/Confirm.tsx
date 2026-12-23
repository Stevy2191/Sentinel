import type { ReactNode } from 'react'
import { FormError } from '../feedback/FormError'
import { Button, Modal } from '../ui'

interface ConfirmProps {
  title: string
  action: string
  busy: boolean
  error: unknown
  onConfirm: () => void
  onClose: () => void
  children: ReactNode
}

export function Confirm({ title, action, busy, error, onConfirm, onClose, children }: ConfirmProps) {
  return (
    <Modal
      open
      onClose={onClose}
      title={title}
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={busy} onClick={onConfirm}>
            {action}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>{children}</p>
        <FormError error={error} />
      </div>
    </Modal>
  )
}
