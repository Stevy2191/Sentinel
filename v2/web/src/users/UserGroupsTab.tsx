import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { PickList } from '../list/Picker'
import { Button, Modal, TextInput } from '../ui'
import { usePeople } from './access'
import { useUserGroups, type UserGroup } from './user-groups'

const MOST = 1000

/** Who alerts go to together. */
export function UserGroupsTab({ onEdit }: { onEdit: (group: UserGroup) => void }) {
  const groups = useUserGroups()
  if (groups.isError) return <ErrorState error={groups.error} what="the user groups" onRetry={() => void groups.refetch()} />
  if (groups.isPending) return <div className="h-80 animate-pulse rounded-xl bg-surface" />
  if (groups.data.length === 0)
    return (
      <div className="rounded-xl border border-line bg-surface">
        <EmptyState title="No user groups yet">A group is who alerts go to together, such as the network team. It gives no permissions.</EmptyState>
      </div>
    )
  return (
    <div className="overflow-x-auto rounded-xl border border-line bg-surface">
      <table className="w-full text-sm" aria-label="User groups">
        <thead className="text-left text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pl-5 pr-3 font-medium">Group</th>
            <th className="px-3 py-2 font-medium">People</th>
            <th className="py-2 pr-5">
              <span className="sr-only">Change</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {groups.data.map((g) => (
            <tr key={g.id} className="border-b border-line/60 last:border-0">
              <td className="break-words py-2.5 pl-5 pr-3">
                <span className="font-semibold">{g.name}</span>
                {g.description && <span className="block text-muted">{g.description}</span>}
              </td>
              <td className="break-words px-3 py-2.5">{g.members.map((m) => (m.disabled ? `${m.name} (turned off)` : m.name)).join(', ') || <span className="text-muted">Nobody</span>}</td>
              <td className="py-2 pr-5 text-right">
                <Button size="sm" aria-label={`Edit ${g.name}`} onClick={() => onEdit(g)}>
                  Edit
                </Button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** A new group, or changes to one. */
export function UserGroupDialog({ group, onClose }: { group?: UserGroup; onClose: () => void }) {
  const client = useQueryClient()
  const people = usePeople()
  const [name, setName] = useState(group?.name ?? '')
  const [description, setDescription] = useState(group?.description ?? '')
  const [members, setMembers] = useState<Array<{ id: number; name: string }>>(group?.members ?? [])
  const [text, setText] = useState('')
  const [deleting, setDeleting] = useState(false)
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['user-groups'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const body = { name, description, members: members.map((m) => m.id) }
      return group ? api('PUT', `/user-groups/${group.id}`, body) : api('POST', '/user-groups', body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/user-groups/${group?.id}`), onSuccess: done })
  if (deleting)
    return (
      <Confirm title={`Delete ${group?.name}?`} action="Delete group" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        The people in it stay.
      </Confirm>
    )
  const taken = new Set(members.map((m) => m.id))
  const wanted = text.trim().toLowerCase()
  const rows = people.data?.filter((p) => !p.disabled && !taken.has(p.id) && `${p.display_name} ${p.username}`.toLowerCase().includes(wanted)).map((p) => ({ id: p.id, name: p.display_name || p.username }))
  return (
    <Modal
      open
      onClose={onClose}
      title={group ? `Edit ${group.name}` : 'New user group'}
      footer={
        <>
          {group && (
            <Button className="mr-auto" onClick={() => setDeleting(true)}>
              Delete…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="user-group" busy={save.isPending}>
            {group ? 'Save' : 'Add group'}
          </Button>
        </>
      }
    >
      <form
        id="user-group"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
        <TextInput label="What it is for" maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} error={fieldError(save.error, 'description')} />
        <PickList label="Search people" text={text} onText={setText} picked={members} onChange={setMembers} keyOf={(m) => m.id} rows={rows} error={people.error} most={MOST} />
        <FormError error={save.error} shown={['name', 'description']} />
      </form>
    </Modal>
  )
}
