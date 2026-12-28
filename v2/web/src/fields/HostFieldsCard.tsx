import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Button, Card, Modal, Select, TextInput } from '../ui'
import { dayText, type HostField } from './custom-fields'

/** What people wrote down about the host. Not there when there is nothing
 * to read or fill in. */
export function HostFieldsCard({ host }: { host: number }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [editing, setEditing] = useState(false)
  const fields = useQuery({ queryKey: ['host', host, 'custom-fields'], queryFn: ({ signal }) => api<HostField[]>('GET', `/hosts/${host}/custom-fields`, undefined, signal) })
  const filled = fields.data?.filter((f) => f.value !== null) ?? []
  if (!fields.isError && (!fields.data?.length || (filled.length === 0 && !mayEdit))) return null
  return (
    <Card
      tight
      title="Custom fields"
      actions={
        mayEdit &&
        fields.data && (
          <Button size="sm" aria-label="Change the custom fields" onClick={() => setEditing(true)}>
            Change
          </Button>
        )
      }
    >
      {fields.isError ? (
        <p className="text-sm text-muted">They could not be loaded: {fields.error.message}</p>
      ) : filled.length === 0 ? (
        <p className="text-sm text-muted">Nothing filled in yet.</p>
      ) : (
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
          {filled.map((f) => (
            <div key={f.field_id} className="contents">
              <dt className="break-words text-muted">{f.name}</dt>
              <dd className="min-w-0 break-words">{f.holds === 'date' ? dayText(f.value ?? '') : f.value}</dd>
            </div>
          ))}
        </dl>
      )}
      {editing && fields.data && <HostFieldsDialog host={host} fields={fields.data} onClose={() => setEditing(false)} />}
    </Card>
  )
}

function HostFieldsDialog({ host, fields, onClose }: { host: number; fields: HostField[]; onClose: () => void }) {
  const client = useQueryClient()
  const [typed, setTyped] = useState<Record<string, string>>({})
  const save = useMutation({
    mutationFn: () => api('PUT', `/hosts/${host}/custom-fields`, { values: typed }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Custom fields"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="host-fields" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="host-fields"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          {fields.map((f) => {
            const value = typed[f.field_id] ?? f.value ?? ''
            const set = (v: string) => setTyped({ ...typed, [f.field_id]: v })
            const error = fieldError(save.error, `values.${f.field_id}`)
            return f.holds === 'choice' ? (
              <Select key={f.field_id} label={f.name} value={value} onChange={(e) => set(e.target.value)} options={[{ value: '', label: '—' }, ...f.choices.map((c) => ({ value: c, label: c }))]} error={error} />
            ) : (
              <TextInput key={f.field_id} label={f.name} type={f.holds === 'date' ? 'date' : 'text'} maxLength={500} value={value} onChange={(e) => set(e.target.value)} error={error} />
            )
          })}
        </div>
        <FormError error={save.error} shown={fields.map((f) => `values.${f.field_id}`)} />
      </form>
    </Modal>
  )
}
