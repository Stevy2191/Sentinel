import { useEffect, useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Button, Modal, Select, TextInput } from '../ui'
import { accessBody, accessProblem, useRoles, type AccessDraft, type Role } from '../users/access'
import { AccessFields } from '../users/AccessFields'
import { useUserGroups } from '../users/user-groups'
import { DIRECTORY, type DirectoryEntry, type DirectoryGroup } from './directory-data'

/** A new group or person from Active Directory, or changes to one. */
export function DirectoryGroupDialog({ group, onClose }: { group: DirectoryGroup | null; onClose: () => void }) {
  const roles = useRoles()
  const folders = useFolders()
  if (roles.data && folders.data) return <GroupForm group={group} roles={roles.data} onClose={onClose} />
  return (
    <Modal open onClose={onClose} title="Group from Active Directory">
      <FormError error={roles.error ?? folders.error} />
    </Modal>
  )
}

type Picked = Pick<DirectoryEntry, 'guid' | 'kind' | 'name'>

function GroupForm({ group, roles, onClose }: { group: DirectoryGroup | null; roles: Role[]; onClose: () => void }) {
  const client = useQueryClient()
  const folders = useFolders()
  const userGroups = useUserGroups()
  const [picked, setPicked] = useState<Picked | null>(group)
  const [access, setAccess] = useState<AccessDraft>({ roles: group?.role_ids ?? [], scope: group && group.scope.length > 0 ? group.scope : null })
  const [alerts, setAlerts] = useState(String(group?.user_group_id ?? ''))
  const [tried, setTried] = useState(false)
  const [removing, setRemoving] = useState(false)
  const problem = accessProblem(access, roles)
  const done = async () => {
    await Promise.all([DIRECTORY, ['users'], ['user-groups']].map((queryKey) => client.invalidateQueries({ queryKey })))
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const body = { guid: picked?.guid, user_group_id: alerts === '' ? null : Number(alerts), ...accessBody(access, roles, folders.data ?? []) }
      return group ? api('PUT', `/auth/directory/groups/${group.id}`, body) : api('POST', '/auth/directory/groups', body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/auth/directory/groups/${group?.id}`), onSuccess: done })
  if (removing) {
    return (
      <Confirm title={`Remove ${group?.name}?`} action={group?.kind === 'person' ? 'Remove person' : 'Remove group'} busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        {group?.kind === 'person' ? 'They are' : 'Its people are'} signed out and lose what it gave them. Whoever is in no other group here can no longer sign in.
      </Confirm>
    )
  }
  return (
    <Modal
      open
      onClose={onClose}
      title={group ? `Edit ${group.name}` : 'Add a group or person'}
      footer={
        <>
          {group && (
            <Button className="mr-auto" onClick={() => setRemoving(true)}>
              Remove…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="directory-group" busy={save.isPending} disabled={!picked}>
            {group ? 'Save' : 'Add'}
          </Button>
        </>
      }
    >
      <form
        id="directory-group"
        className="space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          setTried(true)
          if (!problem) save.mutate()
        }}
      >
        {!group &&
          (picked ? (
            <div className="flex items-center justify-between gap-3 rounded-md border border-line bg-bg px-3 py-2 text-sm">
              <span className="min-w-0 break-words">
                <span className="font-semibold">{picked.name}</span> <span className="text-muted">{picked.kind === 'person' ? 'Person' : 'Group'}</span>
              </span>
              <Button size="sm" onClick={() => setPicked(null)}>
                Pick another
              </Button>
            </div>
          ) : (
            <Find onPick={setPicked} />
          ))}
        {picked && (
          <>
            <AccessFields value={access} onChange={setAccess} roles={roles} problem={tried ? problem : undefined} />
            <Select
              label="Gets alerts with"
              value={alerts}
              onChange={(e) => setAlerts(e.target.value)}
              options={[{ value: '', label: 'No user group' }, ...(userGroups.data ?? []).map((g) => ({ value: String(g.id), label: g.name }))]}
            />
          </>
        )}
        <FormError error={save.error} />
      </form>
    </Modal>
  )
}

/** Looks for a group or person by the start of its name. */
function Find({ onPick }: { onPick: (entry: DirectoryEntry) => void }) {
  const [text, setText] = useState('')
  const [asked, setAsked] = useState('')
  useEffect(() => {
    const t = setTimeout(() => setAsked(text.trim()), 300)
    return () => clearTimeout(t)
  }, [text])
  const found = useQuery({
    queryKey: ['directory-search', asked],
    queryFn: ({ signal }) => api<DirectoryEntry[]>('GET', `/auth/directory/search?q=${encodeURIComponent(asked)}`, undefined, signal),
    enabled: asked.length >= 2,
    placeholderData: keepPreviousData,
    retry: false,
  })
  return (
    <div className="space-y-2">
      <TextInput
        label="Name of the group or person"
        type="search"
        autoFocus
        autoComplete="off"
        spellCheck={false}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.preventDefault()
        }}
      />
      <FormError error={found.error} />
      {asked.length >= 2 && found.data && (
        <ul aria-label="Found in Active Directory" className="max-h-72 divide-y divide-line/60 overflow-y-auto rounded-md border border-line text-sm">
          {found.data.length === 0 && <li className="px-3 py-2 text-muted">Nothing found.</li>}
          {found.data.map((e) => (
            <li key={e.guid}>
              <button type="button" disabled={e.refused !== null} onClick={() => onPick(e)} className="flex w-full items-baseline justify-between gap-3 px-3 py-2 text-left enabled:hover:bg-raised disabled:cursor-not-allowed">
                <span className="min-w-0 break-words">
                  <span className={e.refused ? 'text-muted' : 'font-semibold'}>{e.name}</span>
                  <span className="block text-xs text-muted">{e.refused ?? e.detail}</span>
                </span>
                <span className="shrink-0 text-xs text-muted">{e.kind === 'person' ? 'Person' : 'Group'}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
