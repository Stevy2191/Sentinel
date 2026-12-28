import { createPortal } from 'react-dom'
import { Modal } from '../ui'
import { CredentialEditor } from './CredentialEditor'

/** A new credential, without leaving the page that needs one. That page can be
 * a form too: saving this must not send that. */
export function NewCredentialDialog({ onSaved, onClose }: { onSaved: (id: number) => void; onClose: () => void }) {
  return createPortal(
    <div onSubmit={(e) => e.stopPropagation()}>
      <Modal open onClose={onClose} title="New credential" size="lg">
        <CredentialEditor onSaved={onSaved} onGone={onClose} inDialog />
      </Modal>
    </div>,
    document.body,
  )
}
