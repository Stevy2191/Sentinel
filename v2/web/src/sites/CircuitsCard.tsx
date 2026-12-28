import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { canEverywhere, useMe } from '../auth/session'
import { Load } from '../devices/Load'
import { portPath } from '../devices/ports'
import { Confirm } from '../feedback/Confirm'
import { bits } from '../status/graph'
import { TONES } from '../status/states'
import { Button, Card, cx } from '../ui'
import { CircuitDialog } from './CircuitDialog'
import { CIRCUIT_STATES, contactText, useCircuits, type Circuit } from './circuits'

const TD = 'py-2.5 pr-4'
const NUMBER = 'whitespace-nowrap py-2.5 pr-4 text-right tabular-nums'

/** The internet lines of a site and its links to others. */
export function CircuitsCard({ site }: { site: { id: number; name: string } }) {
  const client = useQueryClient()
  const mayEdit = canEverywhere(useMe(), 'inventory.edit')
  const all = useCircuits(site.id)
  const [editing, setEditing] = useState<Circuit | 'new'>()
  const [deleting, setDeleting] = useState<Circuit>()
  const remove = useMutation({
    mutationFn: (c: Circuit) => api('DELETE', `/circuits/${c.id}`),
    onSuccess: async () => {
      setDeleting(undefined)
      await Promise.all([client.invalidateQueries({ queryKey: ['circuits'] }), client.invalidateQueries({ queryKey: ['redundancy'] })])
    },
  })
  return (
    <Card
      title="Internet and circuits"
      actions={
        mayEdit && (
          <button type="button" className="text-brand hover:underline" onClick={() => setEditing('new')}>
            + Circuit
          </button>
        )
      }
    >
      {all.isError && !all.data ? (
        <p className="text-sm text-muted">Could not load them: {all.error.message}</p>
      ) : !all.data ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : all.data.length === 0 ? (
        <p className="text-sm text-muted">None yet.</p>
      ) : (
        <div className="md:max-h-96 overflow-y-auto">
          <table className="stack flush w-full text-sm" aria-label="Circuits">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                {['State', 'Circuit', 'Used for', 'Port'].map((h) => (
                  <th key={h} className="py-2 pr-4 font-medium">
                    {h}
                  </th>
                ))}
                {['Speed', 'In', 'Out'].map((h) => (
                  <th key={h} className="py-2 pr-4 text-right font-medium">
                    {h}
                  </th>
                ))}
                <th className="w-32 py-2 pr-4 font-medium">Load</th>
                {mayEdit && (
                  <th className="w-32">
                    <span className="sr-only">Change</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {all.data.map((c) => {
                const look = CIRCUIT_STATES[c.state]
                return (
                  <tr key={c.id} className="border-b border-line/60 last:border-0">
                    <td className={TD} data-h="State">
                      <span title={look.name} className={cx('whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[look.tone])}>
                        <span aria-hidden>{look.icon}</span> {look.word}
                      </span>
                    </td>
                    <td className={cx(TD, 'break-words max-md:order-first')} title={c.notes || undefined}>
                      <span className="font-medium">{c.name}</span>
                      {contactText(c) && <span className="block text-xs text-muted">{contactText(c)}</span>}
                    </td>
                    <td className={TD} data-h="Used for">{c.used_for === 'primary' ? 'Primary' : 'Backup'}</td>
                    <td className={cx(TD, 'break-words')} data-h="Port"><span>
                      {c.port ? (
                        <>
                          <Link to={`/hosts/${c.port.host_id}`} className="font-medium text-brand hover:underline">
                            {c.port.host_name}
                          </Link>{' '}
                          <Link to={portPath(c.port.host_id, c.port.id)} className="hover:underline">
                            {c.port.name}
                          </Link>
                        </>
                      ) : c.port_hidden ? (
                        <span className="text-muted">On a device you may not see</span>
                      ) : (
                        '—'
                      )}</span>
                    </td>
                    <td className={NUMBER} data-h="Speed">{c.speed_bps === null ? '—' : bits(c.speed_bps)}</td>
                    <td className={NUMBER} data-h="In">{c.in_bps === null ? '—' : bits(c.in_bps)}</td>
                    <td className={NUMBER} data-h="Out">{c.out_bps === null ? '—' : bits(c.out_bps)}</td>
                    <td className="py-2.5 pr-4" data-h="Load">{c.load_pct === null ? '—' : <Load percent={c.load_pct} />}</td>
                    {mayEdit && (
                      <td className="whitespace-nowrap py-1.5 text-right">
                        <Button size="sm" variant="ghost" aria-label={`Edit ${c.name}`} onClick={() => setEditing(c)}>
                          Edit
                        </Button>
                        <Button size="sm" variant="ghost" aria-label={`Delete ${c.name}`} onClick={() => setDeleting(c)}>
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
      {editing && <CircuitDialog site={site} circuit={editing === 'new' ? undefined : editing} onClose={() => setEditing(undefined)} />}
      {deleting && (
        <Confirm title={`Delete ${deleting.name}?`} action="Delete circuit" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(deleting)} onClose={() => setDeleting(undefined)}>
          The port and its history stay.
        </Confirm>
      )}
    </Card>
  )
}
