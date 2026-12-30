import { useState, type ReactNode } from 'react'
import { Button, Modal } from '../ui'
import { copyText } from '../ui/copy'

interface Props {
  title: string
  /** What it is, for screen readers. */
  label: string
  secret: string
  onClose: () => void
  /** Chooses the form that the secret is shown in. */
  choice?: ReactNode
  /** How to use it. */
  children: ReactNode
}

/** A new secret, which Sentinel shows only now. */
export function ShownOnce({ title, label, secret, onClose, choice, children }: Props) {
  const [copied, setCopied] = useState<{ text: string; ok: boolean } | null>(null)
  const result = copied?.text === secret ? copied.ok : null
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
        {choice}
        <code aria-label={label} className="block select-all whitespace-pre-wrap break-all rounded-md border border-line bg-bg p-3 font-mono">
          {secret}
        </code>
        <div className="flex items-center gap-3">
          <Button size="sm" onClick={() => void copyText(secret).then((ok) => setCopied({ text: secret, ok }))}>
            Copy
          </Button>
          <span role="status" className="text-muted">
            {result === true && '✓ Copied'}
            {result === false && 'Could not copy: select it and copy it yourself.'}
          </span>
        </div>
        <p className="text-muted">{children}</p>
      </div>
    </Modal>
  )
}
