import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { fromZoned } from '../time/zoned'
import { useTimeZone } from '../time/useTimeZone'
import { useTicketState } from '../tickets/desk'
import { Button, Checkbox, Field, Modal, Select, TextInput, cx, useToast } from '../ui'
import { hoursFrom, QUIET_FOR, WORST_FIRST, skippedText, type ActionResult, type Problem, type ProblemAction } from './problems'

interface Texts {
  title: string
  about?: string
  button: string
  done: string
  note: string
}

const TEXTS: Record<ProblemAction, Texts> = {
  acknowledge: { title: 'Acknowledge', about: 'Tells everyone that somebody is on it.', button: 'Acknowledge', done: 'acknowledged', note: 'Note' },
  unacknowledge: { title: 'Take back the acknowledgement of', button: 'Take back', done: 'open to anyone again', note: 'Note' },
  comment: { title: 'Comment on', button: 'Add comment', done: 'commented on', note: 'Comment' },
  close: { title: 'Close', about: 'For a problem that does not end by itself.', button: 'Close problem', done: 'closed', note: 'Note' },
  severity: { title: 'Change the severity of', about: 'Lasts until the check’s own state changes.', button: 'Change', done: 'changed', note: 'Why' },
  suppress: { title: 'Suppress', about: 'Hides it from the list and tells nobody until then.', button: 'Suppress', done: 'suppressed', note: 'Note' },
  unsuppress: { title: 'Stop suppressing', button: 'Stop suppressing', done: 'back in the list', note: 'Note' },
  ticket: { title: 'Ticket for', button: 'Save', done: 'updated', note: 'Note' },
  open_ticket: { title: 'Open a ticket for', button: 'Open ticket', done: 'on its way to the service desk', note: 'Note' },
}
/** `ticket` while the problem has none. */
const LINK_TICKET: Texts = { title: 'Link an existing ticket to', button: 'Link ticket', done: 'linked to the ticket', note: 'Note' }
const NEEDS_NOTE: ProblemAction[] = ['comment', 'severity']

interface ActionDialogProps {
  action: ProblemAction
  ids: number[]
  /** The one problem it is about, if it is only one. */
  problem?: Problem
  /** Names it in the title. */
  name?: string
  onClose: () => void
  onDone?: () => void
}

/** Does one thing to one problem or many, with a note for the timeline. */
export function ActionDialog({ action, ids, problem, name, onClose, onDone }: ActionDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const zone = useTimeZone()
  const [note, setNote] = useState('')
  const [sticky, setSticky] = useState(true)
  const [stop, setStop] = useState(true)
  const [severity, setSeverity] = useState<string>(problem?.severity ?? 'warning')
  const [quiet, setQuiet] = useState('4')
  const [until, setUntil] = useState('')
  const [ticket, setTicket] = useState(problem?.ticket?.number ?? '')
  const [url, setUrl] = useState(problem?.ticket?.url ?? '')
  const [fixed, setFixed] = useState(false)
  const desk = useTicketState(problem?.id ?? 0, action === 'ticket' && problem !== undefined).data
  const own = desk?.ticket?.number
  const leaves = own && ticket.trim().replace(/^[# ]+/, '') !== own
  const text = action === 'ticket' && !problem?.ticket ? LINK_TICKET : TEXTS[action]
  const needsNote = NEEDS_NOTE.includes(action)

  const more = (): object => {
    switch (action) {
      case 'acknowledge':
        return { sticky, stop_escalation: stop }
      case 'comment':
        return { fixed }
      case 'severity':
        return { severity }
      case 'suppress':
        return { until: quiet === 'until' ? (fromZoned(until, zone) ?? '') : hoursFrom(Date.now(), quiet) }
      case 'ticket':
        return { ticket: ticket.trim(), url: url.trim() }
      default:
        return {}
    }
  }
  const save = useMutation({
    mutationFn: () => api<ActionResult>('POST', '/problems/actions', { ids, action, note: note.trim(), ...more() }),
    onSuccess: async ({ changed, skipped }) => {
      const detail = skippedText(skipped)
      if (changed.length > 0) {
        toast.push({ kind: 'success', title: `${changed.length === 1 ? 'Problem' : `${changed.length} problems`} ${text.done}`, detail: detail || undefined })
        onDone?.()
      } else {
        toast.push({ kind: 'info', title: 'Nothing changed', detail })
      }
      await client.invalidateQueries()
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)

  return (
    <Modal
      open
      onClose={onClose}
      title={`${text.title} ${name ?? (ids.length === 1 ? 'the problem' : `${ids.length} problems`)}`}
      description={text.about}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="problem-action" busy={save.isPending}>
            {text.button}
          </Button>
        </>
      }
    >
      <form
        id="problem-action"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        {action === 'severity' && <Select label="Severity" value={severity} onChange={(e) => setSeverity(e.target.value)} options={WORST_FIRST} error={error('severity')} />}
        {action === 'suppress' && (
          <>
            <Select label="For how long" value={quiet} onChange={(e) => setQuiet(e.target.value)} options={QUIET_FOR} error={quiet === 'until' ? undefined : error('until')} />
            {quiet === 'until' && <TextInput label="Until" type="datetime-local" required value={until} onChange={(e) => setUntil(e.target.value)} help={`In ${zone} time.`} error={error('until')} />}
          </>
        )}
        {action === 'ticket' && (
          <>
            <TextInput label="Ticket" value={ticket} maxLength={100} onChange={(e) => setTicket(e.target.value)} help={`Its number or name.${problem?.ticket ? ' Empty removes the ticket.' : ''}`} error={error('ticket')} />
            <TextInput label="Link" type="url" value={url} maxLength={2000} placeholder="https://" onChange={(e) => setUrl(e.target.value)} error={error('url')} />
            {desk && !own && <p className="text-sm text-muted">For a ticket you opened yourself. Sentinel shows it on the problem, but won’t update or close it.</p>}
            {leaves && <p className="text-sm text-warn">Sentinel then no longer updates or closes ticket {own}.</p>}
          </>
        )}
        <Field label={text.note} required={needsNote} error={error('note')}>
          {({ id, describedBy, invalid }) => (
            <textarea
              id={id}
              rows={3}
              required={needsNote}
              maxLength={5000}
              value={note}
              onChange={(e) => setNote(e.target.value)}
              aria-invalid={invalid || undefined}
              aria-describedby={describedBy}
              className={cx('w-full rounded-md border bg-bg px-3 py-2 text-sm text-fg', invalid ? 'border-crit' : 'border-line')}
            />
          )}
        </Field>
        {action === 'comment' && <Checkbox label="This fixed it" checked={fixed} onChange={(e) => setFixed(e.target.checked)} />}
        {action === 'acknowledge' && (
          <>
            <Checkbox label="Until the problem is over" checked={sticky} onChange={(e) => setSticky(e.target.checked)} help="Otherwise only until its state changes, such as from warning to critical." />
            <Checkbox label="Stop further alerts" checked={stop} onChange={(e) => setStop(e.target.checked)} help="Otherwise repeats and later steps go on." />
          </>
        )}
        <FormError error={save.error} shown={['note', 'severity', 'until', 'ticket', 'url']} />
      </form>
    </Modal>
  )
}
