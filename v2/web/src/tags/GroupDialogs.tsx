import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import type { TagGroup } from '../inventory/queries'
import { Button, Checkbox, Modal, TextInput, useToast } from '../ui'
import { fromDrafts, movedRow, toDrafts } from './choices'

/** A new tag group, or changes to one. */
export function GroupDialog({ group, onClose, onDelete }: { group?: TagGroup; onClose: () => void; onDelete: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState(group?.name ?? '')
  const [description, setDescription] = useState(group?.description ?? '')
  const [hidden, setHidden] = useState(group?.hidden ?? false)
  const [choices, setChoices] = useState(() => (group ? toDrafts(group) : [0, 1].map((row) => ({ row, id: null, name: '', builtIn: false }))))
  const rows = useRef(choices.length)
  const list = useRef<HTMLUListElement>(null)
  const save = useMutation({
    mutationFn: () => {
      const body = { name, description, hidden, choices: group?.read_only ? [] : fromDrafts(choices) }
      return group ? api('PUT', `/tags/groups/${group.id}`, body) : api('POST', '/tags/groups', body)
    },
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  const add = () => {
    flushSync(() => setChoices([...choices, { row: rows.current++, id: null, name: '', builtIn: false }]))
    list.current?.querySelector<HTMLInputElement>('li:last-child input')?.focus()
  }
  return (
    <Modal
      open
      onClose={onClose}
      title={group ? `Edit ${group.name}` : 'Your own group'}
      description={group ? undefined : 'Such as Department, with the choices Finance, Courts and Library.'}
      footer={
        <>
          {group && !group.built_in && (
            <Button className="mr-auto" onClick={onDelete}>
              Delete…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="tag-group" busy={save.isPending}>
            {group ? 'Save' : 'Add group'}
          </Button>
        </>
      }
    >
      <form
        id="tag-group"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
        <TextInput label="What it is for" maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} error={fieldError(save.error, 'description')} />
        {group?.read_only ? (
          <p className="text-sm text-muted">Its choices are your sites. Change those in Folders and sites.</p>
        ) : (
          <fieldset className="space-y-2">
            <legend className="text-sm font-medium">Choices</legend>
            <ul ref={list} className="space-y-2">
              {choices.map((c, i) => (
                <li key={c.row} className="flex items-center gap-1">
                  <input
                    aria-label={`Choice ${i + 1}`}
                    value={c.name}
                    maxLength={64}
                    required={c.id !== null}
                    onChange={(e) => setChoices(choices.map((x) => (x.row === c.row ? { ...x, name: e.target.value } : x)))}
                    onKeyDown={(e) => {
                      if (e.key !== 'Enter' || c.name.trim() === '' || i < choices.length - 1) return
                      e.preventDefault()
                      add()
                    }}
                    className="h-10 min-w-0 flex-1 rounded-md border border-line bg-bg px-3 text-sm"
                  />
                  <Button size="sm" variant="ghost" aria-label={`Move choice ${i + 1} up`} disabled={i === 0} onClick={() => setChoices(movedRow(choices, c.row, -1))}>
                    ↑
                  </Button>
                  <Button size="sm" variant="ghost" aria-label={`Move choice ${i + 1} down`} disabled={i === choices.length - 1} onClick={() => setChoices(movedRow(choices, c.row, 1))}>
                    ↓
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Remove choice ${i + 1}`}
                    title={c.builtIn ? 'Built-in choices can be renamed, not removed' : undefined}
                    disabled={c.builtIn}
                    onClick={() => setChoices(choices.filter((x) => x.row !== c.row))}
                  >
                    ✕
                  </Button>
                </li>
              ))}
            </ul>
            <Button size="sm" onClick={add}>
              + Choice
            </Button>
          </fieldset>
        )}
        {group && <Checkbox label="Hide this group" help="It is no longer offered. Hosts keep their tags, and rules that use it still work." checked={hidden} onChange={(e) => setHidden(e.target.checked)} />}
        <FormError error={save.error} shown={['name', 'description']} />
      </form>
    </Modal>
  )
}

export function DeleteGroupDialog({ group, onClose }: { group: TagGroup; onClose: () => void }) {
  const client = useQueryClient()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/tags/groups/${group.id}`),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Confirm title={`Delete ${group.name}?`} action="Delete group" danger busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
      {group.hosts === 0 ? 'No host has a tag in it.' : `${group.hosts === 1 ? '1 host loses its' : `${group.hosts} hosts lose their`} tag in this group.`} This cannot be undone.
    </Confirm>
  )
}

export function ResetDialog({ onClose }: { onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const reset = useMutation({
    mutationFn: () => api('POST', '/tags/reset'),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
      toast.push({ kind: 'success', title: 'The built-in groups are back to their defaults' })
    },
  })
  return (
    <Confirm title="Reset built-ins to defaults?" action="Reset" busy={reset.isPending} error={reset.error} onConfirm={() => reset.mutate()} onClose={onClose}>
      The names, order and choices of the built-in groups go back to how they came, and hidden ones show again. Your own groups, the choices you added and the tags on hosts stay.
    </Confirm>
  )
}

interface ConfirmProps {
  title: string
  action: string
  danger?: boolean
  busy: boolean
  error: unknown
  onConfirm: () => void
  onClose: () => void
  children: React.ReactNode
}

function Confirm({ title, action, danger, busy, error, onConfirm, onClose, children }: ConfirmProps) {
  return (
    <Modal
      open
      onClose={onClose}
      title={title}
      size="sm"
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
        <p>{children}</p>
        <FormError error={error} />
      </div>
    </Modal>
  )
}
