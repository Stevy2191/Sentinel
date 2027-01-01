import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'
import type { FollowUp, Report } from './api'
import { dueText } from './due'

/** What is still to do after an incident, with who does it and when. */
export function FollowUps({ report: r }: { report: Report }) {
  const [open, setOpen] = useState<FollowUp | 'new' | null>(null)
  const client = useQueryClient()
  const tick = useMutation({
    mutationFn: ({ id, done }: { id: number; done: boolean }) => api('PATCH', `/reports/follow-ups/${id}`, { done }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['reports'] }),
  })
  return (
    <div className="space-y-3">
      <ul aria-label="Follow-ups" className="space-y-1 text-sm">
        {r.follow_ups.map((f) => (
          <li key={f.id} className="flex items-start gap-2.5 rounded-md px-2 py-2 hover:bg-raised">
            <input type="checkbox" aria-label={`${f.text}: done`} checked={f.done_at !== null} onChange={(e) => tick.mutate({ id: f.id, done: e.target.checked })} className="mt-0.5 h-4 w-4" />
            <button type="button" onClick={() => setOpen(f)} className="min-w-0 flex-1 text-left">
              <span className={f.done_at ? 'text-muted line-through' : 'font-medium'}>{f.text}</span>
              <span className="block text-xs text-muted">{[f.owner, f.due && dueText(f.due), f.ticket].filter(Boolean).join(' · ')}</span>
            </button>
          </li>
        ))}
      </ul>
      <FormError error={tick.error} />
      <Button size="sm" onClick={() => setOpen('new')}>
        + Add a follow-up
      </Button>
      {open && <FollowUpForm report={r.id} of={open === 'new' ? null : open} onClose={() => setOpen(null)} />}
    </div>
  )
}

export function FollowUpForm({ report, of, onClose }: { report: number | null; of: FollowUp | null; onClose: () => void }) {
  const [text, setText] = useState(of?.text ?? '')
  const [owner, setOwner] = useState(of?.owner ?? '')
  const [due, setDue] = useState(of?.due ?? '')
  const [ticket, setTicket] = useState(of?.ticket ?? '')
  const client = useQueryClient()
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['reports'] })
    onClose()
  }
  const body = { text, owner, due: due || null, ticket }
  const save = useMutation({ mutationFn: () => (of ? api('PATCH', `/reports/follow-ups/${of.id}`, body) : api('POST', `/reports/${report}/follow-ups`, body)), onSuccess: done })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/reports/follow-ups/${of?.id}`), onSuccess: done })
  return (
    <Modal
      open
      onClose={onClose}
      title={of ? 'Change follow-up' : 'Add a follow-up'}
      footer={
        <>
          {of && (
            <Button busy={remove.isPending} onClick={() => remove.mutate()}>
              Delete
            </Button>
          )}
          <Button variant="primary" busy={save.isPending} disabled={!text.trim()} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <TextInput label="What" required maxLength={500} value={text} onChange={(e) => setText(e.target.value)} error={fieldError(save.error, 'text')} />
        <TextInput label="Who" maxLength={150} value={owner} onChange={(e) => setOwner(e.target.value)} />
        <div className="grid grid-cols-2 gap-4">
          <TextInput label="Due" type="date" value={due} onChange={(e) => setDue(e.target.value)} error={fieldError(save.error, 'due')} />
          <TextInput label="Ticket" maxLength={100} value={ticket} onChange={(e) => setTicket(e.target.value)} />
        </div>
        <FormError error={save.error ?? remove.error} shown={['text', 'due']} />
      </div>
    </Modal>
  )
}
