import { useEffect } from 'react'
import { useSearchParams } from 'react-router'
import { ChannelChip } from '../alerts/ChannelChip'
import { ChannelEditor } from '../alerts/ChannelEditor'
import { CHANNEL_KINDS, channelState, useChannel } from '../alerts/channels'
import { useChannels, type Channel } from '../alerts/media'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { withParam } from '../list/address'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Button, cx, type Column } from '../ui'

const FACETS: Facet<Channel>[] = [
  { key: 'kind', label: 'Kind', of: (x) => ({ key: x.kind, name: CHANNEL_KINDS[x.kind]?.label ?? x.kind }) },
  { key: 'state', label: 'State', of: (x) => (x.enabled ? (['ok'].includes(channelState(x).kind) ? { key: 'ok', name: 'OK' } : { key: 'trouble', name: 'Needs a look' }) : { key: 'off', name: 'Off' }) },
]
const SEARCH = (x: Channel) => [x.name, CHANNEL_KINDS[x.kind]?.label ?? x.kind]

/** The ways Sentinel can send a message, with their settings. */
export function AlertChannels() {
  const channels = useChannels()
  const [params, setParams] = useSearchParams()
  const asked = params.get('channel')
  const adding = asked === 'new'
  const shown = adding ? undefined : (channels.data?.find((c) => String(c.id) === asked) ?? channels.data?.[0])
  const channel = useChannel(shown?.id)
  // Put the first one in the address: a new one that sorts before it must
  // not take its place under someone's hands.
  const id = shown?.id
  useEffect(() => {
    if (asked === null && id !== undefined) setParams(withParam('channel', String(id)), { replace: true })
  }, [asked, id, setParams])
  const columns: Column<Channel>[] = [
    {
      key: 'name',
      header: 'Channel',
      sortValue: (x) => x.name,
      render: (x) => (
        <button type="button" aria-current={x.id === id || undefined} onClick={() => open(String(x.id))} className={cx('text-left [overflow-wrap:anywhere] hover:underline', x.id === id && 'font-semibold')}>
          {x.name}
        </button>
      ),
    },
    { key: 'state', header: 'State', phone: 'mark', sortValue: (x) => channelState(x).word, render: (x) => <ChannelChip channel={x} /> },
    { key: 'sent', header: 'Sent 7 d', phone: 'small', align: 'right', sortValue: (x) => x.sent, render: (x) => x.sent.toLocaleString('en-US') },
  ]
  const open = (channel: string) => void setParams(withParam('channel', channel), { flushSync: true })
  const failed = [channels, channel].find((q) => q.isError && !q.data)
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Alert channels"
        actions={
          <Button variant="primary" onClick={() => open('new')}>
            + Channel
          </Button>
        }
      />
      {failed ? (
        <ErrorState error={failed.error} what="the channels" onRetry={() => void failed.refetch()} />
      ) : (
        <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-[minmax(17rem,2fr)_minmax(0,3fr)]">
          <div className="flex min-h-0 flex-col gap-3">
            {adding && <p className="rounded-lg light-edge bg-raised px-4 py-2.5 text-sm font-semibold">New channel</p>}
            <div className="min-h-0 flex-1">
              <SiftedTable label="Channels" columns={columns} rows={channels.data ?? []} rowKey={(x) => String(x.id)} current={shown && String(shown.id)} facets={FACETS} search={SEARCH} placeholder="Channel" loading={channels.isPending} />
            </div>
          </div>
          <div className="min-h-0 overflow-y-auto">
            {(adding || channel.data) && <ChannelEditor key={shown?.id ?? 'new'} channel={adding ? undefined : channel.data} row={shown} onSaved={(id) => open(String(id))} onGone={() => setParams(withParam('channel', null), { flushSync: true })} />}
          </div>
        </div>
      )}
    </div>
  )
}
