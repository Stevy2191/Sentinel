import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, Select } from '../ui'
import { personMatches, useInvitations, usePeople, type Invitation, type Person, type Role } from './access'
import { Chip } from '../ui/Chip'
import { Confirm } from '../feedback/Confirm'

const SOURCE = { local: 'Local', ad: 'Active Directory', entra: 'Microsoft' }

export function PeopleTab({ roles, onEdit, onDelete }: { roles: Role[]; onEdit: (person: Person) => void; onDelete: (person: Person) => void }) {
  const people = usePeople()
  const [query, setQuery] = useState('')
  const [role, setRole] = useState('')
  if (people.isError) return <ErrorState error={people.error} what="the people" onRetry={() => void people.refetch()} />
  if (people.isPending) return <div className="h-80 animate-pulse rounded-xl bg-surface" />
  const shown = people.data.filter((p) => personMatches(p, query, role === '' ? null : Number(role)))
  // Everyone is local until a directory is linked: no column for it then.
  const sources = people.data.some((p) => p.source !== 'local')
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end gap-3">
        <input
          type="search"
          aria-label="Search people"
          placeholder="Search people"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="h-10 w-72 max-md:w-full rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70"
        />
        <Select label="Role" value={role} onChange={(e) => setRole(e.target.value)} options={[{ value: '', label: 'All roles' }, ...roles.map((r) => ({ value: String(r.id), label: r.name }))]} />
      </div>
      <div className="overflow-x-auto rounded-xl border border-line bg-surface">
        <table className="stack w-full text-sm" aria-label="People">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pl-5 pr-3 font-medium">Name</th>
              {sources && <th className="px-3 py-2 font-medium">Source</th>}
              <th className="px-3 py-2 font-medium">Role</th>
              <th className="px-3 py-2 font-medium">Sites</th>
              <th className="px-3 py-2 font-medium">Second step</th>
              <th className="px-3 py-2 font-medium">Last sign-in</th>
              <th className="py-2 pr-5">
                <span className="sr-only">Change</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {shown.map((p) => (
              <tr key={p.id} className="border-b border-line/60 last:border-0">
                <td className="py-2.5 pl-5 pr-3">
                  <span className="font-semibold">{p.display_name || p.username}</span> {p.disabled && <Chip kind="plain">Turned off</Chip>} {p.locked && <Chip kind="warn">Locked for now</Chip>}
                  <span className="block text-muted">{p.username}</span>
                </td>
                {sources && <td data-h="Source" className="px-3 py-2.5">{SOURCE[p.source]}</td>}
                <td data-h="Role" className="px-3 py-2.5">
                  <span><Roles list={p.roles} roles={roles} /></span>
                </td>
                <td data-h="Sites" className="px-3 py-2.5">{p.scope.map((s) => s.path).join(', ') || 'Every site'}</td>
                <td data-h="Second step" className="px-3 py-2.5"><span>{p.source === 'local' && !p.second_step_required ? <Chip kind="plain">Off</Chip> : p.mfa ? <Chip kind="ok">On</Chip> : <Chip kind="warn">Not set up yet</Chip>}</span></td>
                <td data-h="Last sign-in" className="px-3 py-2.5">{p.last_sign_in_at ? <Time at={p.last_sign_in_at} style="relative" /> : <span className="text-muted">Never</span>}</td>
                <td className="whitespace-nowrap py-2 pr-5 text-right">
                  {p.disabled && (
                    <Button size="sm" className="mr-2" aria-label={`Delete ${p.username}`} onClick={() => onDelete(p)}>
                      Delete
                    </Button>
                  )}
                  <Button size="sm" aria-label={`Edit ${p.username}`} onClick={() => onEdit(p)}>
                    Edit
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {shown.length === 0 && <p className="px-5 py-4 text-sm text-muted">Nobody matches.</p>}
      </div>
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
  const guard = useStepUp()
  const open = useInvitations()
  const [ending, setEnding] = useState<Invitation | null>(null)
  const revoke = useMutation({
    mutationFn: (id: number) => guard(() => api('DELETE', `/users/invitations/${id}`)),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['invitations'] })
      setEnding(null)
    },
  })
  if (open.isError) return <ErrorState error={open.error} what="the open invitations" onRetry={() => void open.refetch()} />
  if (!open.data?.length) return null
  return (
    <section aria-labelledby="invitations" className="rounded-xl border border-line bg-surface">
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
