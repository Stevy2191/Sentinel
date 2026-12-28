import { Fragment, useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { OUTCOMES } from '../alerts/media'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, Card, Checkbox, ScrollBox, STICKY_HEAD, cx, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import type { Webhook, WebhookDelivery } from './webhooks'

const ROWS = 50

/** What a webhook was sent, newest first, and what came back. */
export function WebhookLog({ webhook: w }: { webhook: Webhook }) {
  const client = useQueryClient()
  const toast = useToast()
  const [failed, setFailed] = useState(false)
  /** Where each page after the first begins. */
  const [pages, setPages] = useState<number[]>([])
  const [open, setOpen] = useState<number>()
  const before = pages.at(-1)
  // One more than is shown says whether there is another page.
  const query = new URLSearchParams({ limit: String(ROWS + 1), ...(failed ? { failed: 'true' } : {}), ...(before === undefined ? {} : { before: String(before) }) }).toString()
  const log = useQuery({
    queryKey: ['webhook-log', w.id, query],
    queryFn: ({ signal }) => api<WebhookDelivery[]>('GET', `/webhooks/${w.id}/deliveries?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    refetchInterval: 10_000,
  })
  const resend = useMutation({
    mutationFn: (id: number) => api('POST', `/webhooks/${w.id}/deliveries/${id}/resend`),
    onSuccess: () => {
      toast.push({ kind: 'success', title: 'On its way again' })
      return client.invalidateQueries({ queryKey: ['webhook-log', w.id] })
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not send it again', detail: e.message }),
  })
  const rows = log.data?.slice(0, ROWS) ?? []
  const last = rows.at(-1)
  return (
    <Card title="What was sent" actions={<Checkbox label="Only failed" checked={failed} onChange={(e) => (setFailed(e.target.checked), setPages([]))} />}>
      {log.isError && !log.data ? (
        <ErrorState error={log.error} what="the log" onRetry={() => void log.refetch()} />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted">{log.isPending ? 'Loading…' : failed ? 'Nothing failed' : 'Nothing yet'}</p>
      ) : (
        <ScrollBox label="What was sent">
          <table className="w-full text-sm" aria-label="Events sent">
            <thead className={cx('text-left text-xs text-muted', STICKY_HEAD)}>
              <tr>
                <th className="w-32 py-2 pr-3 font-medium">Time</th>
                <th className="px-3 py-2 font-medium">Event</th>
                <th className="py-2 pl-3 font-medium">Outcome</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => {
                const { word, icon, kind } = OUTCOMES[d.state]
                return (
                  <Fragment key={d.id}>
                    <tr className="border-t border-line/60 align-top">
                      <td className="py-2.5 pr-3">
                        <Time at={d.at} />
                      </td>
                      <td className="px-3 py-2.5">
                        <button type="button" aria-expanded={open === d.id} onClick={() => setOpen(open === d.id ? undefined : d.id)} className="text-left font-mono text-xs leading-5 text-brand hover:underline">
                          {d.event}
                        </button>
                      </td>
                      <td className="py-2.5 pl-3">
                        <Chip kind={kind}>
                          <span aria-hidden>{icon}</span> {word}
                          {d.attempts > 1 && ` after ${d.attempts} tries`}
                        </Chip>
                        {(d.status !== null || d.answer) && <span className="mt-0.5 block text-xs text-muted [overflow-wrap:anywhere]">{[d.status, d.answer].filter(Boolean).join(' · ')}</span>}
                        {d.next_try && d.attempts > 0 && (
                          <span className="mt-0.5 block text-xs text-muted">
                            Next try <Time at={d.next_try} style="relative" />
                          </span>
                        )}
                      </td>
                    </tr>
                    {open === d.id && (
                      <tr>
                        <td colSpan={3} className="space-y-2 pb-3">
                          <div className="flex flex-wrap items-center gap-3">
                            <Button size="sm" disabled={!w.enabled || d.state === 'queued' || d.state === 'sending'} busy={resend.isPending} onClick={() => resend.mutate(d.id)}>
                              Send again
                            </Button>
                            {d.problem_id !== null && (
                              <Link to={`/problems/${d.problem_id}`} className="text-brand hover:underline">
                                Open the problem
                              </Link>
                            )}
                          </div>
                          {d.body ? (
                            <pre aria-label="JSON" className="whitespace-pre-wrap rounded-md border border-line bg-bg p-3 font-mono text-xs [overflow-wrap:anywhere]">
                              {JSON.stringify(d.body, null, 2)}
                            </pre>
                          ) : (
                            <p className="text-xs text-muted">Its JSON is written with the first try.</p>
                          )}
                        </td>
                      </tr>
                    )}
                  </Fragment>
                )
              })}
            </tbody>
          </table>
        </ScrollBox>
      )}
      {(pages.length > 0 || (log.data?.length ?? 0) > ROWS) && (
        <div className="mt-3 flex justify-end gap-2">
          <Button size="sm" disabled={pages.length === 0} onClick={() => setPages(pages.slice(0, -1))}>
            Newer
          </Button>
          <Button size="sm" disabled={(log.data?.length ?? 0) <= ROWS || log.isPlaceholderData} onClick={() => last && setPages([...pages, last.id])}>
            Older
          </Button>
        </div>
      )}
    </Card>
  )
}
