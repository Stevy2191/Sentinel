import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { ShownOnce } from '../feedback/ShownOnce'
import { withParam } from '../list/address'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Button, cx, type Column } from '../ui'
import { WebhookChip } from '../webhooks/WebhookChip'
import { WebhookEditor } from '../webhooks/WebhookEditor'
import { WebhookLog } from '../webhooks/WebhookLog'
import { useWebhooks, webhookState, type Webhook, type WebhookKey } from '../webhooks/webhooks'

const FACETS: Facet<Webhook>[] = [
  { key: 'state', label: 'State', of: (x) => (x.enabled ? (['ok'].includes(webhookState(x).kind) ? { key: 'ok', name: 'OK' } : { key: 'trouble', name: 'Needs a look' }) : { key: 'off', name: 'Off' }) },
]
const SEARCH = (x: Webhook) => [x.name, x.server]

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
    if (asked === null && id !== undefined) setParams(withParam('webhook', String(id)), { replace: true })
  }, [asked, id, setParams])
  const columns: Column<Webhook>[] = [
    {
      key: 'name',
      header: 'Webhook',
      sortValue: (x) => x.name,
      render: (x) => (
        <button type="button" aria-current={x.id === id || undefined} onClick={() => open(String(x.id))} className={cx('text-left [overflow-wrap:anywhere] hover:underline', x.id === id && 'font-semibold')}>
          {x.name}
        </button>
      ),
    },
    { key: 'state', header: 'State', phone: 'mark', sortValue: (x) => webhookState(x).word, render: (x) => <WebhookChip webhook={x} /> },
  ]
  const open = (webhook: string) => void setParams(withParam('webhook', webhook), { flushSync: true })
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
          <div className="flex min-h-0 flex-col gap-3">
            {adding && <p className="rounded-lg light-edge bg-raised px-4 py-2.5 text-sm font-semibold">New webhook</p>}
            <div className="min-h-0 flex-1">
              <SiftedTable label="Webhooks" columns={columns} rows={webhooks.data ?? []} rowKey={(x) => String(x.id)} current={shown && String(shown.id)} facets={FACETS} search={SEARCH} placeholder="Webhook" loading={webhooks.isPending} />
            </div>
          </div>
          <div className="min-h-0 space-y-5 overflow-y-auto">
            {(adding || shown) && <WebhookEditor key={id ?? 'new'} webhook={shown} onKey={setMade} onGone={() => setParams(withParam('webhook', null), { flushSync: true })} />}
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
