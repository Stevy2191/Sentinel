import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Choose } from '../alerts/Choose'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Field, Modal, TextInput, useToast } from '../ui'
import { useRecipients, type Report } from './api'

/** Sends a report to people, as an attachment. */
export function EmailReport({ report: r, onClose }: { report: Report; onClose: () => void }) {
  const people = useRecipients()
  const client = useQueryClient()
  const toast = useToast()
  const [users, setUsers] = useState<number[]>([])
  const [emails, setEmails] = useState('')
  const [note, setNote] = useState('')
  const [formats, setFormats] = useState<string[]>(['pdf'])
  const rows = people.data?.map((p) => ({ key: String(p.id), name: p.name, id: p.id }))
  const others = emails.split(/[\s,;]+/).filter(Boolean)
  const send = useMutation({
    mutationFn: () => api('POST', `/reports/${r.id}/email`, { users, emails: others, note, formats }),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: 'Report sent' })
      onClose()
      await client.invalidateQueries({ queryKey: ['reports'] })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Email this report"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={send.isPending} disabled={users.length + others.length === 0 || formats.length === 0} onClick={() => send.mutate()}>
            Send
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Choose title="People" none="Choose people" picked={rows?.filter((p) => users.includes(p.id)) ?? []} rows={rows} error={people.error} onChange={(p) => setUsers(p.map((x) => x.id))} />
        <TextInput label="Other email addresses" value={emails} onChange={(e) => setEmails(e.target.value)} help="Separated by commas." error={fieldError(send.error, 'emails')} />
        <Field label="Message">{({ id }) => <textarea id={id} rows={3} maxLength={2000} value={note} onChange={(e) => setNote(e.target.value)} className="w-full rounded-md border border-line bg-bg px-3 py-2 text-sm" />}</Field>
        <div className="flex gap-6">
          {(['pdf', 'docx'] as const).map((f) => (
            <Checkbox key={f} label={f === 'pdf' ? 'PDF' : 'Word'} checked={formats.includes(f)} onChange={(e) => setFormats(e.target.checked ? [...formats, f] : formats.filter((x) => x !== f))} />
          ))}
        </div>
        <FormError error={send.error} shown={['emails']} />
      </div>
    </Modal>
  )
}
