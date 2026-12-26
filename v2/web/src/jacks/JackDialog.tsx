import { useState } from 'react'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'
import { useSaveJack, type WallJack } from './jacks'

/** The wall jack of one port. */
export function JackDialog({ port, at, jack, onClose }: { port: number; at: string; jack?: WallJack; onClose: () => void }) {
  const [draft, setDraft] = useState<WallJack>({ room: jack?.room ?? '', jack: jack?.jack ?? '' })
  const save = useSaveJack()
  const send = (to: WallJack) => save.mutate({ port, ...to }, { onSuccess: onClose })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Wall jack of ${at}`}
      footer={
        <>
          {jack && (
            <Button className="mr-auto" variant="danger" disabled={save.isPending} onClick={() => send({ room: '', jack: '' })}>
              Delete
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="jack" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="jack"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          send(draft)
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Room" maxLength={100} placeholder="Room 214" value={draft.room} onChange={(e) => setDraft({ ...draft, room: e.target.value })} error={fieldError(save.error, 'room')} />
          <TextInput label="Jack" maxLength={100} placeholder="2B-17" value={draft.jack} onChange={(e) => setDraft({ ...draft, jack: e.target.value })} error={fieldError(save.error, 'jack')} />
        </div>
        <FormError error={save.error} shown={['room', 'jack']} />
      </form>
    </Modal>
  )
}
