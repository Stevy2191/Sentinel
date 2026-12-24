import { useEffect } from 'react'
import { useSearchParams } from 'react-router'
import { ChannelChip } from '../alerts/ChannelChip'
import { ChannelEditor } from '../alerts/ChannelEditor'
import { useChannel } from '../alerts/channels'
import { useChannels } from '../alerts/media'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { Button, cx } from '../ui'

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
    if (asked === null && id !== undefined) setParams({ channel: String(id) }, { replace: true })
  }, [asked, id, setParams])
  const open = (channel: string) => void setParams({ channel }, { flushSync: true })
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
          <div className="min-h-0 overflow-y-auto rounded-xl border border-line bg-surface">
            <table className="w-full text-sm" aria-label="Channels">
              <thead className="text-left text-xs text-muted">
                <tr className="border-b border-line">
                  <th className="px-4 py-2.5 font-medium">Channel</th>
                  <th className="px-2 py-2.5 font-medium">State</th>
                  <th className="px-4 py-2.5 text-right font-medium">Sent 7 d</th>
                </tr>
              </thead>
              <tbody>
                {adding && (
                  <tr className="border-b border-line/60 bg-raised font-semibold">
                    <td colSpan={3} className="px-4 py-2.5">
                      New channel
                    </td>
                  </tr>
                )}
                {channels.data?.map((c) => (
                  <tr key={c.id} className={cx('border-b border-line/60', c.id === shown?.id && 'bg-raised font-semibold')}>
                    <td className="px-4 py-2.5">
                      <button type="button" aria-current={c.id === shown?.id || undefined} onClick={() => open(String(c.id))} className="break-words text-left hover:underline">
                        {c.name}
                      </button>
                    </td>
                    <td className="px-2 py-2.5">
                      <ChannelChip channel={c} />
                    </td>
                    <td className="px-4 py-2.5 text-right font-normal tabular-nums">{c.sent.toLocaleString('en-US')}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="min-h-0 overflow-y-auto">
            {(adding || channel.data) && <ChannelEditor key={shown?.id ?? 'new'} channel={adding ? undefined : channel.data} row={shown} onSaved={(id) => open(String(id))} onGone={() => setParams({}, { flushSync: true })} />}
          </div>
        </div>
      )}
    </div>
  )
}
