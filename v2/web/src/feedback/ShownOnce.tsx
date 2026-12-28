import { useState, type ReactNode } from 'react'
import { Button, Modal } from '../ui'
import { copyText } from '../ui/copy'

interface Props {
  title: string
  /** What it is, for screen readers. */
  label: string
  secret: string
  onClose: () => void
  /** How to use it. */
  children: ReactNode
}

/** A new secret, which Sentinel shows only now. */
export function ShownOnce({ title, label, secret, onClose, children }: Props) {
  const [copied, setCopied] = useState<boolean | null>(null)
  return (
    <Modal
      open
      onClose={onClose}
      title={title}
      description="Copy it now. Sentinel cannot show it again."
      footer={
        <Button variant="primary" onClick={onClose}>
          I saved it
        </Button>
      }
    >
      <div className="space-y-3 text-sm">
        <code aria-label={label} className="block select-all break-all rounded-md border border-line bg-bg p-3 font-mono">
          {secret}
        </code>
        <div className="flex items-center gap-3">
          <Button size="sm" onClick={() => void copyText(secret).then(setCopied)}>
            Copy
          </Button>
          <span role="status" className="text-muted">
            {copied === true && '✓ Copied'}
            {copied === false && 'Could not copy: select it and copy it yourself.'}
          </span>
        </div>
        <p className="text-muted">{children}</p>
      </div>
    </Modal>
  )
}
