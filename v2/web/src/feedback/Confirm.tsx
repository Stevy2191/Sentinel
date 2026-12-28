import type { ReactNode } from 'react'
import { FormError } from './FormError'
import { Button, Modal } from '../ui'

interface ConfirmProps {
  title: string
  action: string
  busy: boolean
  /** False for what does no harm. */
  danger?: boolean
  size?: 'sm' | 'md'
  error: unknown
  onConfirm: () => void
  onClose: () => void
  children: ReactNode
}

export function Confirm({ title, action, danger = true, size = 'sm', busy, error, onConfirm, onClose, children }: ConfirmProps) {
  return (
    <Modal
      open
      onClose={onClose}
      title={title}
      size={size}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant={danger ? 'danger' : 'primary'} busy={busy} onClick={onConfirm}>
            {action}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        {typeof children === 'string' ? <p>{children}</p> : children}
        <FormError error={error} />
      </div>
    </Modal>
  )
}
