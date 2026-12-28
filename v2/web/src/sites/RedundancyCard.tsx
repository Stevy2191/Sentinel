import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { canEverywhere, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { TONES } from '../status/states'
import { Time } from '../time/Time'
import { Button, Card, cx } from '../ui'
import { GroupDialog } from './GroupDialog'
import { GROUP_STATES, memberName, routeText, useGroups, type Group } from './groups'

interface RedundancyCardProps {
  site: { id: number; name: string }
  sites: Array<{ id: number; name: string }>
}

const TD = 'py-2.5 pr-4'

/** What backs each other up at a site, and what is used now. */
export function RedundancyCard({ site, sites }: RedundancyCardProps) {
  const client = useQueryClient()
  const mayEdit = canEverywhere(useMe(), 'inventory.edit')
  const all = useGroups(site.id)
  const [editing, setEditing] = useState<Group | 'new'>()
  const [deleting, setDeleting] = useState<Group>()
  const remove = useMutation({
    mutationFn: (g: Group) => api('DELETE', `/redundancy/${g.id}`),
    onSuccess: async () => {
      setDeleting(undefined)
      await client.invalidateQueries()
    },
  })
  return (
    <Card
      title="Redundancy"
      actions={
        mayEdit && (
          <button type="button" className="text-brand hover:underline" onClick={() => setEditing('new')}>
            + Group
          </button>
        )
      }
    >
      {all.isError && !all.data ? (
        <p className="text-sm text-muted">Could not load it: {all.error.message}</p>
      ) : !all.data ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : all.data.length === 0 ? (
        <p className="text-sm text-muted">No groups yet. A group is two or more lines, ports or hosts that back each other up.</p>
      ) : (
        <div className="md:max-h-96 overflow-y-auto">
          <table className="w-full text-sm" aria-label="Redundancy groups">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                {['State', 'Group', 'Using now'].map((h) => (
                  <th key={h} className="py-2 pr-4 font-medium">
                    {h}
                  </th>
                ))}
                {mayEdit && (
                  <th className="w-32">
                    <span className="sr-only">Change</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {all.data.map((g) => {
                const look = GROUP_STATES[g.state]
                const used = g.members.filter((m) => m.in_use).map(memberName)
                const check = g.members.find((m) => m.used_for === 'primary')?.host_id
                return (
                  <tr key={g.id} className="border-b border-line/60 last:border-0">
                    <td className={TD}>
                      <span title={look.name} className={cx('whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[look.tone])}>
                        <span aria-hidden>{look.icon}</span> {look.word}
                      </span>
                    </td>
                    <td className={cx(TD, 'break-words')}>
                      {g.service_id && check ? (
                        <Link to={`/services/${g.service_id}`} title="Its history and problems" className="font-medium hover:underline">
                          {g.name}
                        </Link>
                      ) : (
                        <span className="font-medium">{g.name}</span>
                      )}
                      <span className="block text-xs text-muted">{g.members.map(memberName).join(', ')}</span>
                      {g.route_to && <span className="block text-xs text-muted">{routeText(g)}</span>}
                    </td>
                    <td className={cx(TD, 'break-words')}>
                      {g.state === 'unknown' || used.length === 0 ? '—' : used.join(', ')}
                      {g.state !== 'ok' && g.state !== 'unknown' && (
                        <span className="block text-xs text-muted">
                          Since <Time at={g.since} style="relative" />
                        </span>
                      )}
                    </td>
                    {mayEdit && (
                      <td className="whitespace-nowrap py-1.5 text-right">
                        <Button size="sm" variant="ghost" aria-label={`Edit group ${g.name}`} onClick={() => setEditing(g)}>
                          Edit
                        </Button>
                        <Button size="sm" variant="ghost" aria-label={`Delete group ${g.name}`} onClick={() => setDeleting(g)}>
                          Delete
                        </Button>
                      </td>
                    )}
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {editing && <GroupDialog site={site} sites={sites} group={editing === 'new' ? undefined : editing} onClose={() => setEditing(undefined)} />}
      {deleting && (
        <Confirm title={`Delete ${deleting.name}?`} action="Delete group" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(deleting)} onClose={() => setDeleting(undefined)}>
          Its check goes with it. What was in the group stays.
        </Confirm>
      )}
    </Card>
  )
}
