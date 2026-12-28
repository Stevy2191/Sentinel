import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { HOLDS, SHOWN_ON, choicesToSave, reminderText, type ChoiceRow, type CustomField, type Holds, type ShownOn } from './custom-fields'

/** A new custom field, or changes to one. */
export function FieldDialog({ field, onClose }: { field?: CustomField; onClose: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState(field?.name ?? '')
  const [holds, setHolds] = useState<Holds>(field?.holds ?? 'text')
  const [shownOn, setShownOn] = useState<ShownOn>(field?.shown_on ?? 'all')
  const [choices, setChoices] = useState<ChoiceRow[]>(() => (field?.choices.length ? field.choices.map((c, row) => ({ row, was: c, name: c })) : [0, 1].map((row) => ({ row, was: null, name: '' }))))
  const [reminds, setReminds] = useState(!!field && reminderText(field) !== null)
  const [warn, setWarn] = useState(String(field?.warn_days ?? 60))
  const [high, setHigh] = useState(String(field?.high_days ?? 14))
  const [deleting, setDeleting] = useState(false)
  const rows = useRef(choices.length)
  const list = useRef<HTMLUListElement>(null)
  // Reminders are checks on hosts, so more than the fields can change.
  const done = async () => {
    await client.invalidateQueries()
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const on = holds === 'date' && reminds
      const body = { name, holds, shown_on: shownOn, choices: holds === 'choice' ? choicesToSave(choices) : [], warn_days: on ? Number(warn) : null, high_days: on ? Number(high) : null }
      return field ? api('PUT', `/custom-fields/${field.id}`, body) : api('POST', '/custom-fields', body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/custom-fields/${field?.id}`), onSuccess: done })
  if (deleting && field)
    return (
      <Confirm title={`Delete ${field.name}?`} action="Delete field" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        {field.filled === 0 ? 'It is not filled in on any host.' : `What is filled in on ${field.filled === 1 ? '1 host' : `${field.filled} hosts`} is deleted too.`} This cannot be undone.
      </Confirm>
    )
  const error = (f: string) => fieldError(save.error, f)
  const add = () => {
    flushSync(() => setChoices([...choices, { row: rows.current++, was: null, name: '' }]))
    list.current?.querySelector<HTMLInputElement>('li:last-child input')?.focus()
  }
  return (
    <Modal
      open
      onClose={onClose}
      title={field ? 'Edit field' : 'New field'}
      footer={
        <>
          {field && (
            <Button className="mr-auto" variant="ghost" onClick={() => setDeleting(true)}>
              Delete…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="custom-field" busy={save.isPending}>
            {field ? 'Save' : 'Add field'}
          </Button>
        </>
      }
    >
      <form
        id="custom-field"
        className="space-y-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={error('name')} />
        <div className="grid gap-4 sm:grid-cols-2">
          <Select label="Holds" value={holds} disabled={!!field} title={field && 'This cannot be changed. Add another field instead.'} onChange={(e) => setHolds(e.target.value as Holds)} options={HOLDS} error={error('holds')} />
          <Select label="Shown on" value={shownOn} onChange={(e) => setShownOn(e.target.value as ShownOn)} options={SHOWN_ON} />
        </div>
        {holds === 'choice' && (
          <fieldset className="space-y-2">
            <legend className="font-medium">Choices</legend>
            <ul ref={list} className="max-h-72 space-y-2 overflow-y-auto p-0.5">
              {choices.map((c, i) => (
                <li key={c.row} className="flex items-center gap-1">
                  <input
                    aria-label={`Choice ${i + 1}`}
                    value={c.name}
                    maxLength={64}
                    required={c.was !== null}
                    onChange={(e) => setChoices(choices.map((x) => (x.row === c.row ? { ...x, name: e.target.value } : x)))}
                    onKeyDown={(e) => {
                      if (e.key !== 'Enter' || c.name.trim() === '' || i < choices.length - 1) return
                      e.preventDefault()
                      add()
                    }}
                    className="h-10 min-w-0 flex-1 rounded-md border border-line bg-bg px-3"
                  />
                  <Button size="sm" variant="ghost" aria-label={`Remove choice ${i + 1}`} onClick={() => setChoices(choices.filter((x) => x.row !== c.row))}>
                    ✕
                  </Button>
                </li>
              ))}
            </ul>
            {error('choices') && <p className="text-crit">{error('choices')}</p>}
            <Button size="sm" onClick={add}>
              + Choice
            </Button>
          </fieldset>
        )}
        {holds === 'date' && (
          <>
            <Checkbox label="Remind before this date" checked={reminds} onChange={(e) => setReminds(e.target.checked)} />
            {reminds && (
              <div className="grid gap-4 sm:grid-cols-2">
                <TextInput label="Warning, days before" type="number" required min={1} max={3650} value={warn} onChange={(e) => setWarn(e.target.value)} error={error('warn_days')} />
                <TextInput label="High, days before" type="number" required min={0} max={3650} value={high} onChange={(e) => setHigh(e.target.value)} error={error('high_days')} />
              </div>
            )}
          </>
        )}
        <FormError error={save.error} shown={['name', 'holds', 'choices', 'warn_days', 'high_days']} />
      </form>
    </Modal>
  )
}
