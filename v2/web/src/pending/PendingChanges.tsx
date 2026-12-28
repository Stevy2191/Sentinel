import { useEffect, useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api, HELD, type HeldEvent } from '../api/client'
import { objectText } from '../audit/audit'
import { lines } from '../audit/details'
import { useStepUp } from '../auth/step-up'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Time } from '../time/Time'
import { Button, Modal, useToast } from '../ui'
import { becomesText, PENDING, usePending, willText, type PendingPlan } from './pending'

/** In the top bar: how many changes wait. Not there when none do. Opens the
 * review, which also opens when a change was just left for it. */
export function PendingChanges() {
  const waiting = usePending().data?.length ?? 0
  const [open, setOpen] = useState(false)
  const toast = useToast()
  const client = useQueryClient()
  useEffect(() => {
    const held = (e: Event) => {
      void client.invalidateQueries({ queryKey: PENDING })
      if ((e as HeldEvent).detail === 'later') toast.push({ kind: 'success', title: 'Left for review. Nothing has changed yet.' })
      else setOpen(true)
    }
    window.addEventListener(HELD, held)
    return () => window.removeEventListener(HELD, held)
  }, [client, toast])
  return (
    <>
      {waiting > 0 && (
        <button type="button" onClick={() => setOpen(true)} className="whitespace-nowrap rounded-full bg-warn/15 px-3 py-1 text-sm font-semibold text-warn hover:brightness-125">
          {waiting} {waiting === 1 ? 'change waits' : 'changes wait'}
        </button>
      )}
      {open && <Review onClose={() => setOpen(false)} />}
    </>
  )
}

function Review({ onClose }: { onClose: () => void }) {
  const [without, setWithout] = useState<number[]>([])
  const guard = useStepUp()
  const toast = useToast()
  const client = useQueryClient()
  const all = usePending()
  const ids = all.data?.map((w) => w.id).filter((id) => !without.includes(id))
  const plan = useQuery({
    queryKey: [...PENDING, 'plan', ids],
    queryFn: ({ signal }) => api<PendingPlan>('POST', '/pending-changes/preview', { ids }, signal),
    enabled: ids !== undefined && !all.isFetching,
    placeholderData: keepPreviousData,
    gcTime: 0,
    staleTime: 0,
  })
  const refresh = () => client.invalidateQueries({ queryKey: PENDING })
  const activate = useMutation({
    mutationFn: (p: PendingPlan) => guard(() => api('POST', '/pending-changes/activate', { ids: p.changes.map((c) => c.id), based_on: p.based_on })),
    onSuccess: async () => {
      onClose()
      toast.push({ kind: 'success', title: 'The changes are live' })
      await client.invalidateQueries()
    },
    onError: refresh,
  })
  const discard = useMutation({
    mutationFn: (id: number) => api('DELETE', `/pending-changes/${id}`),
    onSettled: refresh,
  })
  const p = plan.data
  const stale = plan.isFetching || plan.isPlaceholderData
  const none = all.data?.length === 0 && !all.isFetching
  const blocked = p?.changes.some((c) => c.why !== null)
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title="Review changes"
      description={none ? undefined : 'Nothing below has changed yet.'}
      footer={
        <>
          <Button onClick={onClose}>{none ? 'Close' : 'Keep for later'}</Button>
          {!none && (
            <Button variant="primary" disabled={!p || stale || blocked || p.changes.length === 0} busy={activate.isPending} onClick={() => p && activate.mutate(p)}>
              Activate
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-5 text-sm">
        {none ? (
          <p>No changes wait.</p>
        ) : (all.error ?? plan.error) ? (
          <ErrorState error={all.error ?? plan.error} what="the changes" onRetry={() => void refresh()} />
        ) : !p ? (
          <Loading />
        ) : (
          <>
            <ul className="space-y-3">
              {all.data?.map((w) => {
                const c = p.changes.find((x) => x.id === w.id)
                return (
                  <li key={w.id} className="rounded-md border border-line p-3">
                    <div className="flex items-start gap-3">
                      <label className="flex min-w-0 flex-1 items-start gap-3 text-muted">
                        <input type="checkbox" className="mt-0.5 h-4 w-4 accent-primary" checked={!without.includes(w.id)} onChange={(e) => setWithout(e.target.checked ? without.filter((x) => x !== w.id) : [...without, w.id])} />
                        <span className="min-w-0 break-words">
                          {w.by}
                          {w.by_kind === 'api_token' && ' (API token)'}, <Time at={new Date(w.at * 1000).toISOString()} />
                        </span>
                      </label>
                      <Button size="sm" busy={discard.isPending && discard.variables === w.id} onClick={() => discard.mutate(w.id)} aria-label={`Discard the change of ${w.by}`}>
                        Discard
                      </Button>
                    </div>
                    {c?.why && <p className="mt-2 rounded-md border border-crit/40 bg-crit/10 px-3 py-2">It cannot be done now: {c.why}</p>}
                    {c && c.entries.length > 0 && (
                      <ul className="mt-2 space-y-1.5 pl-7">
                        {c.entries.filter((e) => e.action !== 'hosts.bulk_edit').map((e) => (
                          <li key={e.seq} className="break-words">
                            <span className="font-medium">
                              {willText(e)}: {objectText(e)}
                            </span>
                            {lines(e).map((l) => (
                              <span key={l} className="block text-muted">
                                {l}
                              </span>
                            ))}
                          </li>
                        ))}
                        {c.more > 0 && <li className="text-muted">and {c.more} more</li>}
                      </ul>
                    )}
                  </li>
                )
              })}
            </ul>
            {p.hosts_changed > 0 && (
              <details open={p.hosts_changed <= 5}>
                <summary className="cursor-pointer font-semibold">{p.hosts_changed === 1 ? '1 host gets other settings' : `${p.hosts_changed} hosts get other settings`}</summary>
                <ul className="mt-2 space-y-1.5">
                  {p.hosts.map((h) => (
                    <li key={h.host_id} className="break-words">
                      {h.name}
                      <span className="block text-muted">{h.settings.map(becomesText).join(', ')}</span>
                    </li>
                  ))}
                  {p.hosts_changed > p.hosts.length && <li className="text-muted">and {p.hosts_changed - p.hosts.length} more</li>}
                </ul>
              </details>
            )}
          </>
        )}
        <FormError error={activate.error ?? discard.error} />
      </div>
    </Modal>
  )
}
