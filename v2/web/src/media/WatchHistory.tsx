import { useState } from 'react'
import { uptime } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { HOW, notAllowed, titleOf, useWatched, type Watched } from './watching'

const FIRST = 50
const MOST = 200

/** What was watched last, from the media server itself. */
export function WatchHistory({ host, name }: { host: number; name: string }) {
  const [limit, setLimit] = useState(FIRST)
  const { data, error } = useWatched(host, limit)
  const items = data?.items
  return (
    <Card title="Watch history" detail={`from ${name}; Sentinel keeps none of it`}>
      {items?.length ? (
        <>
          <div className="overflow-x-auto">
            <table className="w-full min-w-[40rem] text-sm" aria-label="Watch history">
              <thead>
                <tr className="border-b border-line text-left text-xs text-muted">
                  <th className="py-1.5 pr-4 font-medium">Started</th>
                  <th className="py-1.5 pr-4 font-medium">Who</th>
                  <th className="w-2/5 py-1.5 pr-4 font-medium">What</th>
                  <th className="py-1.5 pr-4 font-medium">On</th>
                  <th className="py-1.5 pr-4 font-medium">How</th>
                  <th className="py-1.5 font-medium">Played</th>
                </tr>
              </thead>
              <tbody>
                {items.map((w, i) => (
                  <tr key={`${w.started} ${w.who} ${i}`} className="border-b border-line/60 align-top last:border-0">
                    <td className="py-2 pr-4">{w.started !== null ? <Time at={w.started} /> : '—'}</td>
                    <td className="break-words py-2 pr-4">{w.who}</td>
                    <td className="break-words py-2 pr-4">{titleOf(w)}</td>
                    <td className="break-words py-2 pr-4">{w.player || '—'}</td>
                    <td className="py-2 pr-4">{w.method ? HOW[w.method] : '—'}</td>
                    <td className="py-2">{played(w)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {items.length >= limit && limit < MOST && (
            <Button className="mt-3" onClick={() => setLimit(MOST)}>
              Show more
            </Button>
          )}
        </>
      ) : (
        <p className="text-sm text-muted">{data ? (data.message ?? 'Nothing was watched yet.') : error instanceof Error ? error.message : 'Asking the media server…'}</p>
      )}
    </Card>
  )
}

function played(w: Watched): string {
  if (w.played === null) return '—'
  return w.length ? `${uptime(w.played)} of ${uptime(w.length)}` : uptime(w.played)
}

/** The last few, for the overview. */
export function LastWatched({ host, onAll }: { host: number; onAll: () => void }) {
  const { data, error } = useWatched(host, 5)
  // Why it does not answer is told once, next to it.
  if (notAllowed(error) || !data?.items) return null
  return (
    <Card
      title="Last watched"
      actions={
        <button type="button" className="text-brand hover:underline" onClick={onAll}>
          Watch history
        </button>
      }
    >
      {data.items.length === 0 && <p className="text-sm text-muted">Nothing was watched yet.</p>}
      <ul className="divide-y divide-line/60 text-sm" aria-label="Last watched">
        {data.items.map((w, i) => (
          <li key={`${w.started} ${w.who} ${i}`} className="flex items-baseline justify-between gap-3 py-2">
            <span className="min-w-0 break-words">
              {titleOf(w)}
              <span className="block text-xs text-muted">
                {w.who}
                {w.started !== null && (
                  <>
                    , <Time at={w.started} />
                  </>
                )}
              </span>
            </span>
            {w.played !== null && <span className="shrink-0 text-muted">{uptime(w.played)}</span>}
          </li>
        ))}
      </ul>
    </Card>
  )
}
