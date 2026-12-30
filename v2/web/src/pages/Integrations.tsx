import { Link } from 'react-router'
import { useActions } from '../alerts/actions'
import { ChannelChip } from '../alerts/ChannelChip'
import { usedFor } from '../alerts/channels'
import { useChannels } from '../alerts/media'
import { TestChannel } from '../alerts/TestChannel'
import { PageHeader } from '../app/PageHeader'
import { useAssistants } from '../assistants/assistants'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { deskState, useDesk } from '../tickets/desk'
import { buttonClass } from '../ui'
import { Chip } from '../ui/Chip'
import { WebhooksSection } from '../webhooks/WebhooksSection'

const CHANNELS = '/config/integrations/channels'

/** Every outside system Sentinel talks to. */
export function Integrations() {
  const channels = useChannels()
  const actions = useActions()
  const me = useMe()
  return (
    <div className="space-y-5">
      <PageHeader title="Integrations" />
      {channels.isError && !channels.data ? (
        <ErrorState error={channels.error} what="the channels" onRetry={() => void channels.refetch()} />
      ) : (
        <section aria-labelledby="alerting" className="rounded-xl border border-line bg-surface">
          <div className="flex flex-wrap items-center gap-3 px-5 pb-2 pt-4">
            <h2 id="alerting" className="flex-1 text-lg font-semibold">
              Alerting: how messages reach people
            </h2>
            <Link to={`${CHANNELS}?channel=new`} className={buttonClass('secondary')}>
              + Channel
            </Link>
          </div>
          <table className="w-full text-sm" aria-labelledby="alerting">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="px-5 py-2 font-medium">Channel</th>
                <th className="px-3 py-2 font-medium">State</th>
                <th className="px-3 py-2 font-medium max-md:hidden">Used for</th>
                <th className="px-3 py-2 text-right font-medium max-sm:hidden">Sent 7 d</th>
                <th className="px-5 py-2">
                  <span className="sr-only">Test</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {channels.data?.map((c) => (
                <tr key={c.id} className="border-b border-line/60 last:border-0">
                  <td className="break-words px-5 py-2.5">
                    <Link to={`${CHANNELS}?channel=${c.id}`} className="text-brand hover:underline">
                      {c.name}
                    </Link>
                  </td>
                  <td className="px-3 py-2.5">
                    <ChannelChip channel={c} />
                  </td>
                  <td className="break-words px-3 py-2.5 max-md:hidden">{usedFor(c, actions.data) || <span className="text-muted">Nothing yet</span>}</td>
                  <td className="px-3 py-2.5 text-right tabular-nums max-sm:hidden">{c.sent.toLocaleString('en-US')}</td>
                  <td className="px-5 py-2 text-right">
                    <TestChannel channel={c} size="sm" />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      <ServiceDesk />
      {can(me, 'api.use') && <Assistants />}
      <WebhooksSection />
    </div>
  )
}

function ServiceDesk() {
  const desk = useDesk()
  if (desk.isError && !desk.data) return <ErrorState error={desk.error} what="the service desk" onRetry={() => void desk.refetch()} />
  const state = desk.data && deskState(desk.data)
  return (
    <section aria-labelledby="service-desk" className="flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface px-5 py-4 text-sm">
      <h2 id="service-desk" className="flex-1 text-lg font-semibold">
        Tickets: Zoho Desk
      </h2>
      {state && (
        <Chip kind={state.kind}>
          {state.icon} {state.word}
        </Chip>
      )}
      <Link to="/config/integrations/zoho-desk" className={buttonClass('secondary')}>
        {desk.data?.connected ? 'Settings' : 'Set up'}
      </Link>
    </section>
  )
}

function Assistants() {
  const { data } = useAssistants()
  return (
    <section aria-labelledby="assistants" className="flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface px-5 py-4 text-sm">
      <h2 id="assistants" className="flex-1 text-lg font-semibold">
        AI assistants
      </h2>
      {data && data.waiting > 0 && <Chip kind="warn">{data.waiting} waiting for your yes</Chip>}
      {data && <Chip kind={data.enabled ? 'ok' : 'plain'}>{data.enabled ? 'On' : 'Off'}</Chip>}
      <Link to="/config/integrations/mcp" className={buttonClass('secondary')}>
        Open
      </Link>
    </section>
  )
}
