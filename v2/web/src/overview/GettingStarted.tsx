import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { useChannels } from '../alerts/media'
import { can, canEverywhere, useMe } from '../auth/session'
import { helpPath } from '../help/data'
import { useFolders } from '../inventory/queries'
import { LIVE } from '../live/live'
import { usePrefs } from '../prefs/prefs'
import type { HostStatus, PageOf } from '../status/types'
import { Card } from '../ui'
import { steps } from './steps'

/** First steps on a new install. Gone once they are done, or hidden. */
export function GettingStarted() {
  const me = useMe()
  const { prefs, update } = usePrefs()
  const mayAdd = can(me, 'inventory.edit')
  const mayInvite = can(me, 'users.manage')
  const mayAlert = canEverywhere(me, 'settings.manage')
  const on = prefs.gettingStarted && mayAdd
  const folders = useFolders()
  const hosts = useQuery({ queryKey: ['getting-started', 'hosts'], queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', '/status/hosts?sort=name&limit=3', undefined, signal), enabled: on, meta: LIVE })
  const users = useQuery({ queryKey: ['getting-started', 'users'], queryFn: ({ signal }) => api<unknown[]>('GET', '/users', undefined, signal), enabled: on && mayInvite })
  const channels = useChannels(on && mayAlert)
  // Nothing rather than a list that turns out to be done.
  if (!on || !hosts.data || !folders.data || (mayInvite && users.isPending) || (mayAlert && channels.isPending)) return null
  const all = steps({ hosts: hosts.data.items.map((h) => h.name), folders: folders.data.length, users: users.data?.length ?? null, alerts: mayAlert && channels.data ? channels.data.some((c) => c.enabled && !c.not_ready) : null })
  const done = all.filter((s) => s.done).length
  if (done === all.length) return null
  return (
    <Card
      title="Getting started"
      detail={`${done} of ${all.length} done`}
      actions={
        <button type="button" className="text-brand hover:underline" onClick={() => update({ gettingStarted: false })}>
          Hide
        </button>
      }
    >
      <ol className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {all.map((s) => (
          <li key={s.title} className="flex gap-3 rounded-lg border border-line p-4 text-sm">
            <span aria-hidden className={s.done ? 'text-ok' : 'text-muted'}>
              {s.done ? '✓' : '○'}
            </span>
            <div className="space-y-1">
              <p className="font-medium">
                {s.done ? (
                  <>
                    {s.title} <span className="sr-only">(done)</span>
                  </>
                ) : (
                  <Link to={s.to} className="text-brand hover:underline">
                    {s.title}
                  </Link>
                )}
              </p>
              <p className="text-muted">
                {s.about}{' '}
                <Link to={helpPath(s.about_in)} className="text-brand hover:underline">
                  How
                </Link>
              </p>
            </div>
          </li>
        ))}
      </ol>
    </Card>
  )
}
