import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { Time } from '../time/Time'
import { Button } from '../ui'
import { Chip } from '../ui/Chip'
import { ASSISTANTS_KEY, MAY, type Assistant } from './assistants'
import { ConnectCommand } from './Connect'

/** Who may connect. Shutting one out needs no second click: it is for when it
 * has to be quick, and letting it in again is as easy. */
export function AssistantList({ assistants, address }: { assistants: Assistant[]; address: string }) {
  const client = useQueryClient()
  const [removing, setRemoving] = useState<Assistant>()
  const [renewed, setRenewed] = useState<Assistant>()
  const again = () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY })
  const change = useMutation({
    mutationFn: ({ id, enabled, may_propose }: Pick<Assistant, 'id' | 'enabled' | 'may_propose'>) => api('PUT', `/assistants/${id}`, { enabled, may_propose }),
    onSettled: again,
  })
  const remove = useMutation({
    mutationFn: (id: number) => api('DELETE', `/assistants/${id}`),
    onSuccess: async () => {
      setRemoving(undefined)
      await again()
    },
  })
  const renew = useMutation({
    mutationFn: (a: Assistant) => api<{ key: string }>('POST', `/assistants/${a.id}/key`),
    onSuccess: (_, a) => setRenewed(a),
    gcTime: 0,
  })
  return (
    <section aria-labelledby="assistants" className="rounded-xl border border-line bg-surface">
      <h2 id="assistants" className="px-5 py-4 text-lg font-semibold">
        Connected
      </h2>
      {assistants.length === 0 ? (
        <p className="border-t border-line px-5 py-4 text-sm text-muted">No assistant yet.</p>
      ) : (
        <ul className="border-t border-line">
          {assistants.map((a) => (
            <li key={a.id} aria-label={a.name} className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line/60 px-5 py-3 text-sm first:border-0">
              <div className="min-w-0 flex-1 basis-48">
                <span className="font-semibold [overflow-wrap:anywhere]">{a.name}</span> {!a.enabled && <Chip kind="crit">Shut out</Chip>}
                <p className="text-xs text-muted">{a.last_seen_at ? <>Last here <Time at={a.last_seen_at} style="relative" /> from {a.last_seen_ip}</> : 'Never here yet'}</p>
              </div>
              {a.enabled && (
                <select
                  aria-label={`${a.name} may`}
                  className="rounded-md border border-line bg-bg px-2 py-1.5"
                  value={a.may_propose ? 'propose' : 'look'}
                  onChange={(e) => change.mutate({ id: a.id, enabled: true, may_propose: e.target.value === 'propose' })}
                >
                  {MAY.map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                </select>
              )}
              <div className="flex gap-2">
                {a.enabled ? (
                  <>
                    {!a.signs_in && (
                      <Button size="sm" aria-label={`New key for ${a.name}`} onClick={() => renew.mutate(a)}>
                        New key
                      </Button>
                    )}
                    <Button size="sm" variant="danger" aria-label={`Shut out ${a.name}`} onClick={() => change.mutate({ ...a, enabled: false })}>
                      Shut out
                    </Button>
                  </>
                ) : (
                  <>
                    <Button size="sm" aria-label={`Let ${a.name} in`} onClick={() => change.mutate({ ...a, enabled: true })}>
                      Let in
                    </Button>
                    <Button size="sm" aria-label={`Remove ${a.name}`} onClick={() => setRemoving(a)}>
                      Remove…
                    </Button>
                  </>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      <div className="px-5 empty:hidden">
        <FormError error={change.error ?? renew.error} />
      </div>
      {removing && (
        <Confirm title={`Remove ${removing.name}?`} action="Remove" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(removing.id)} onClose={() => setRemoving(undefined)}>
          It cannot come back by itself. What it did stays in the audit log.
        </Confirm>
      )}
      {renewed && renew.data && <ConnectCommand name={renewed.name} address={address} secret={renew.data.key} onClose={() => setRenewed(undefined)} />}
    </section>
  )
}
