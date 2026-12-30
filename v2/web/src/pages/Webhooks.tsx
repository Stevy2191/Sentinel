import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { ShownOnce } from '../feedback/ShownOnce'
import { Button, cx } from '../ui'
import { WebhookChip } from '../webhooks/WebhookChip'
import { WebhookEditor } from '../webhooks/WebhookEditor'
import { WebhookLog } from '../webhooks/WebhookLog'
import { useWebhooks, type WebhookKey } from '../webhooks/webhooks'

/** Other systems that get events as JSON. */
export function Webhooks() {
  const webhooks = useWebhooks()
  const [params, setParams] = useSearchParams()
  const [made, setMade] = useState<WebhookKey>()
  const asked = params.get('webhook')
  const adding = asked === 'new'
  const shown = adding ? undefined : (webhooks.data?.find((w) => String(w.id) === asked) ?? webhooks.data?.[0])
  // Put the first one in the address: a new one that sorts before it must
  // not take its place under someone's hands.
  const id = shown?.id
  useEffect(() => {
    if (asked === null && id !== undefined) setParams({ webhook: String(id) }, { replace: true })
  }, [asked, id, setParams])
  const open = (webhook: string) => void setParams({ webhook }, { flushSync: true })
  const add = (
    <Button variant="primary" onClick={() => open('new')}>
      + Webhook
    </Button>
  )
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader title="Webhooks" actions={add} />
      {webhooks.isError && !webhooks.data ? (
        <ErrorState error={webhooks.error} what="the webhooks" onRetry={() => void webhooks.refetch()} />
      ) : webhooks.data?.length === 0 && !adding ? (
        <EmptyState title="No webhooks yet" joke="Nothing on the hook." />
      ) : (
        <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-[minmax(15rem,1fr)_minmax(0,3fr)]">
          <div className="min-h-0 overflow-y-auto rounded-xl border border-line bg-surface">
            <table className="w-full text-sm" aria-label="Webhooks">
              <thead className="text-left text-xs text-muted">
                <tr className="border-b border-line">
                  <th className="px-4 py-2.5 font-medium">Webhook</th>
                  <th className="px-4 py-2.5 font-medium">State</th>
                </tr>
              </thead>
              <tbody>
                {adding && (
                  <tr className="border-b border-line/60 bg-raised font-semibold">
                    <td colSpan={2} className="px-4 py-2.5">
                      New webhook
                    </td>
                  </tr>
                )}
                {webhooks.data?.map((w) => (
                  <tr key={w.id} className={cx('border-b border-line/60', w.id === id && 'bg-raised font-semibold')}>
                    <td className="px-4 py-2.5">
                      <button type="button" aria-current={w.id === id || undefined} onClick={() => open(String(w.id))} className="text-left [overflow-wrap:anywhere] hover:underline">
                        {w.name}
                      </button>
                    </td>
                    <td className="px-4 py-2.5">
                      <WebhookChip webhook={w} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="min-h-0 space-y-5 overflow-y-auto">
            {(adding || shown) && <WebhookEditor key={id ?? 'new'} webhook={shown} onKey={setMade} onGone={() => setParams({}, { flushSync: true })} />}
            {shown && <WebhookLog key={shown.id} webhook={shown} />}
          </div>
        </div>
      )}
      {made && (
        <ShownOnce
          title={`The key for ${made.webhook.name}`}
          label="Key"
          secret={made.key}
          onClose={() => {
            setMade(undefined)
            open(String(made.webhook.id))
          }}
        >
          The other system needs it to check that an event comes from Sentinel.
        </ShownOnce>
      )}
    </div>
  )
}
