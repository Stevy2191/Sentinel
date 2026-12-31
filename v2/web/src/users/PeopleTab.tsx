import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Button, type Column } from '../ui'
import { useInvitations, usePeople, type Invitation, type Person, type Role } from './access'
import { Chip } from '../ui/Chip'
import { Confirm } from '../feedback/Confirm'

const SOURCE = { local: 'Local', ad: 'Active Directory', entra: 'Microsoft' }

const secondStep = (p: Person) => (p.source === 'local' && !p.second_step_required ? { key: 'off', name: 'Off' } : p.mfa ? { key: 'on', name: 'On' } : { key: 'missing', name: 'Not set up yet' })
const nameOf = (p: Person) => p.display_name || p.username
const FACETS: Facet<Person>[] = [
  { key: 'role', label: 'Role', none: 'No role', of: (p) => p.roles.map((r) => ({ key: String(r.id), name: r.name })) },
  { key: 'site', label: 'Sites', none: 'Every site', of: (p) => p.scope.map((s) => ({ key: String(s.id), name: s.path })) },
  { key: 'step', label: 'Second step', of: secondStep },
  { key: 'source', label: 'Source', of: (p) => ({ key: p.source, name: SOURCE[p.source] }) },
  { key: 'state', label: 'State', of: (p) => (p.disabled ? { key: 'off', name: 'Turned off' } : p.directory_out ? { key: 'out', name: 'No access' } : p.locked ? { key: 'locked', name: 'Locked for now' } : { key: 'on', name: 'Can sign in' }) },
]
const SEARCH = (p: Person) => [p.username, p.display_name, p.email]

export function PeopleTab({ roles, onEdit, onDelete }: { roles: Role[]; onEdit: (person: Person) => void; onDelete: (person: Person) => void }) {
  const people = usePeople()
  if (people.isError) return <ErrorState error={people.error} what="the people" onRetry={() => void people.refetch()} />
  if (people.isPending) return <div className="h-80 animate-pulse rounded-xl bg-surface" />
  // Everyone is local until a directory is linked: no column for it then.
  const sources = people.data.some((p) => p.source !== 'local')
  const columns: Column<Person>[] = [
    {
      key: 'name',
      header: 'Name',
      sortValue: nameOf,
      render: (p) => (
        <>
          <span className="font-semibold">{nameOf(p)}</span> {p.disabled && <Chip kind="plain">Turned off</Chip>} {p.directory_out && <Chip kind="plain">No access</Chip>} {p.locked && <Chip kind="warn">Locked for now</Chip>}
          <span className="block text-muted">{p.username}</span>
        </>
      ),
    },
    ...(sources ? [{ key: 'source', header: 'Source', sortValue: (p: Person) => SOURCE[p.source] }] : []),
    { key: 'role', header: 'Role', sortValue: (p) => p.roles.map((r) => r.name).join(', ') || null, render: (p) => <Roles list={p.roles} roles={roles} /> },
    { key: 'sites', header: 'Sites', sortValue: (p) => p.scope.map((s) => s.path).join(', '), render: (p) => p.scope.map((s) => s.path).join(', ') || 'Every site' },
    { key: 'step', header: 'Second step', sortValue: (p) => secondStep(p).name, render: (p) => <Chip kind={({ off: 'plain', on: 'ok', missing: 'warn' } as const)[secondStep(p).key as 'off' | 'on' | 'missing']}>{secondStep(p).name}</Chip> },
    { key: 'last', header: 'Last sign-in', sortValue: (p) => p.last_sign_in_at && Date.parse(p.last_sign_in_at), render: (p) => (p.last_sign_in_at ? <Time at={p.last_sign_in_at} style="relative" /> : <span className="text-muted">Never</span>) },
    {
      key: 'edit',
      header: '',
      align: 'right',
      render: (p) => (
        <span className="whitespace-nowrap">
          {p.disabled && (
            <Button size="sm" className="mr-2" aria-label={`Delete ${p.username}`} onClick={() => onDelete(p)}>
              Delete
            </Button>
          )}
          <Button size="sm" aria-label={`Edit ${p.username}`} onClick={() => onEdit(p)}>
            Edit
          </Button>
        </span>
      ),
    },
  ]
  return (
    <div className="space-y-4">
      <SiftedTable label="People" columns={columns} rows={people.data} rowKey={(p) => String(p.id)} facets={FACETS} search={SEARCH} placeholder="Search people" />
      <Invitations roles={roles} />
    </div>
  )
}

function Roles({ list, roles }: { list: Person['roles']; roles: Role[] }) {
  return (
    <span className="flex flex-wrap gap-1">
      {list.map((r) => (
        <Chip key={r.id} kind={roles.find((x) => x.id === r.id)?.admin ? 'brand' : 'plain'}>
          {r.name}
        </Chip>
      ))}
    </span>
  )
}

/** Invitations nobody used yet; nothing when there are none. */
function Invitations({ roles }: { roles: Role[] }) {
  const client = useQueryClient()
  const open = useInvitations()
  const [ending, setEnding] = useState<Invitation | null>(null)
  const revoke = useMutation({
    mutationFn: (id: number) => api('DELETE', `/users/invitations/${id}`),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['invitations'] })
      setEnding(null)
    },
  })
  if (open.isError) return <ErrorState error={open.error} what="the open invitations" onRetry={() => void open.refetch()} />
  if (!open.data?.length) return null
  return (
    <section aria-labelledby="invitations" className="rounded-lg light-edge bg-surface">
      <h2 id="invitations" className="px-5 pb-2 pt-4 font-semibold">
        Invited, not here yet
      </h2>
      <ul>
        {open.data.map((i) => (
          <li key={i.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-line/60 px-5 py-2.5 text-sm">
            <span className="min-w-48">
              <span className="font-semibold">{i.display_name || i.username}</span>
              <span className="block text-muted">{i.email}</span>
            </span>
            <Roles list={i.roles} roles={roles} />
            <span>{i.scope.map((s) => s.path).join(', ') || 'Every site'}</span>
            <span className="text-muted">
              Link works until <Time at={i.expires_at} />
            </span>
            <Button size="sm" className="ml-auto" aria-label={`Take back the invitation of ${i.username}`} onClick={() => setEnding(i)}>
              Take back
            </Button>
          </li>
        ))}
      </ul>
      {ending && (
        <Confirm title="Take back the invitation?" action="Take it back" busy={revoke.isPending} error={revoke.error} onConfirm={() => revoke.mutate(ending.id)} onClose={() => setEnding(null)}>
          The link sent to {ending.email} stops working.
        </Confirm>
      )}
    </section>
  )
}
