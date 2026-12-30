import { formatValue } from '../status/graph'
import { uptime } from '../system/health'
import { Card } from '../ui'
import { Chip } from '../ui/Chip'
import { HOW, notAllowed, sizes, titleOf, useWatching, type Stream } from './watching'

/** Who is watching now. The media server is asked each time; nothing is kept. */
export function NowPlaying({ host }: { host: number }) {
  const { data, error } = useWatching(host, true)
  if (notAllowed(error)) return null
  const streams = data?.streams
  return (
    <Card title="Now playing">
      {streams?.length ? (
        <div className="overflow-x-auto">
          <table className="w-full min-w-[34rem] text-sm" aria-label="Now playing">
            <thead>
              <tr className="border-b border-line text-left text-xs text-muted">
                <th className="py-1.5 pr-4 font-medium">Who</th>
                <th className="w-2/5 py-1.5 pr-4 font-medium">What</th>
                <th className="py-1.5 pr-4 font-medium">On</th>
                <th className="py-1.5 pr-4 font-medium">How</th>
                <th className="py-1.5 text-right font-medium">Bandwidth</th>
              </tr>
            </thead>
            <tbody>
              {streams.map((s, i) => (
                <tr key={`${s.who} ${s.title} ${i}`} className="border-b border-line/60 align-top last:border-0">
                  <td className="break-words py-2 pr-4">{s.who}</td>
                  <td className="break-words py-2 pr-4">
                    {titleOf(s)}
                    <span className="block text-xs text-muted">{progress(s)}</span>
                  </td>
                  <td className="break-words py-2 pr-4">{s.player}</td>
                  <td className="py-2 pr-4">
                    {s.method === 'converted' ? <Chip kind="brand">{HOW.converted}</Chip> : s.method ? HOW[s.method] : '—'}
                    <span className="block text-xs text-muted">{sizes(s)}</span>
                  </td>
                  <td className="whitespace-nowrap py-2 text-right tabular-nums">{s.bandwidth !== null ? formatValue(s.bandwidth, 'bps') : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="text-sm text-muted">{data ? (data.message ?? 'Nobody is watching.') : error instanceof Error ? error.message : 'Asking the media server…'}</p>
      )}
    </Card>
  )
}

function progress(s: Stream): string {
  const at = s.position !== null && s.length ? `${uptime(s.position)} of ${uptime(s.length)}` : ''
  return [s.paused && 'paused', at].filter(Boolean).join(', ')
}
