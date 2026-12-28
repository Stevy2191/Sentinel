import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'

interface OnOffDialogProps {
  /** `/hosts/7` or `/services/12`. */
  path: string
  name: string
  to: 'paused' | 'disabled'
  onClose: () => void
}

const TEXTS = {
  paused: { title: 'Pause', about: 'No checks and no problems until you turn it on again. The time does not count in its availability.' },
  disabled: { title: 'Disable', about: 'For something out of use. It is not checked, and its settings and history stay.' },
}

/** Pauses or disables a host or service, with a reason others can read. */
export function OnOffDialog({ path, name, to, onClose }: OnOffDialogProps) {
  const client = useQueryClient()
  const [note, setNote] = useState('')
  const save = useMutation({
    mutationFn: () => api('POST', `${path}/state`, { state: to, note: note.trim() }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  const { title, about } = TEXTS[to]
  return (
    <Modal
      open
      onClose={onClose}
      title={`${title} ${name}`}
      description={about}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="on-off" busy={save.isPending}>
            {title}
          </Button>
        </>
      }
    >
      <form
        id="on-off"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Why" value={note} maxLength={500} onChange={(e) => setNote(e.target.value)} help="Optional. Shown to everyone who opens it." error={fieldError(save.error, 'note')} />
        <FormError error={save.error} shown={['note']} />
      </form>
    </Modal>
  )
}
