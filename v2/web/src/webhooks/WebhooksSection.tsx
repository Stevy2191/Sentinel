import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { buttonClass } from '../ui'
import { WebhookChip } from './WebhookChip'
import { eventsText, useWebhooks } from './webhooks'

const PAGE = '/config/integrations/webhooks'

/** The webhooks, on the Integrations page. */
export function WebhooksSection() {
  const webhooks = useWebhooks()
  if (webhooks.isError && !webhooks.data) return <ErrorState error={webhooks.error} what="the webhooks" onRetry={() => void webhooks.refetch()} />
  return (
    <section aria-labelledby="webhooks" className="rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-3 px-5 pb-3 pt-4">
        <h2 id="webhooks" className="flex-1 text-lg font-semibold">
          Webhooks: events for other systems
        </h2>
        <Link to={`${PAGE}?webhook=new`} className={buttonClass('secondary')}>
          + Webhook
        </Link>
      </div>
      {webhooks.data && webhooks.data.length > 0 && (
        <table className="w-full text-sm" aria-labelledby="webhooks">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="px-5 py-2 font-medium">Webhook</th>
              <th className="px-3 py-2 font-medium">State</th>
              <th className="px-3 py-2 font-medium max-md:hidden">Events</th>
              <th className="px-5 py-2 font-medium max-sm:hidden">Server</th>
            </tr>
          </thead>
          <tbody>
            {webhooks.data.map((w) => (
              <tr key={w.id} className="border-b border-line/60 last:border-0">
                <td className="break-words px-5 py-2.5">
                  <Link to={`${PAGE}?webhook=${w.id}`} className="text-brand hover:underline">
                    {w.name}
                  </Link>
                </td>
                <td className="px-3 py-2.5">
                  <WebhookChip webhook={w} />
                </td>
                <td className="px-3 py-2.5 max-md:hidden">{eventsText(w.events)}</td>
                <td className="px-5 py-2.5 [overflow-wrap:anywhere] max-sm:hidden">{w.server}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  )
}
