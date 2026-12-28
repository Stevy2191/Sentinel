import { useEffect, useState, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { ME_KEY } from '../api/query-client'
import { checkForUpdate } from '../update/update'
import { LiveContext, paced, retryDelay, type LiveState } from './live'

/** Lists load at most this often, however much is changing. */
const GAP = 2_000
/** Without a connection (a proxy may block it), look this often. */
const FALLBACK = 30_000
/** With one, too: a check that finds the same as before is no change, but
 * its time and numbers are new. */
const REFRESH = 60_000

/** One stream of changes for the whole tab (#57). It is closed while the tab
 * is hidden; coming back connects again and loads what is on screen. */
export function LiveProvider({ children }: { children: ReactNode }) {
  const client = useQueryClient()
  const [state, setState] = useState<LiveState>('waiting')

  useEffect(() => {
    let source: EventSource | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    let attempt = 0
    const load = paced(() => client.invalidateQueries({ predicate: (q) => q.meta?.live === true }), GAP)

    const disconnect = () => {
      clearTimeout(timer)
      source?.close()
      source = null
    }
    const connect = () => {
      disconnect()
      setState('waiting')
      const es = new EventSource('/api/v2/live')
      source = es
      es.addEventListener('ready', () => {
        attempt = 0
        setState('live')
        // Whatever changed while nobody told us.
        load.run()
        // An update restarts the server, which ends every stream.
        void checkForUpdate()
      })
      es.addEventListener('change', load.run)
      es.onerror = () => {
        disconnect()
        setState('waiting')
        // The stream also ends when the session does; EventSource can't say.
        void client.invalidateQueries({ queryKey: ME_KEY })
        timer = setTimeout(connect, retryDelay(attempt++))
      }
    }
    const onVisibility = () => {
      if (document.hidden) {
        disconnect()
        setState('paused')
      } else if (!source) {
        attempt = 0
        connect()
      }
    }
    const fallback = setInterval(() => {
      if (!document.hidden && source?.readyState !== EventSource.OPEN) {
        load.run()
        void checkForUpdate()
      }
    }, FALLBACK)
    const refresh = setInterval(() => {
      if (source?.readyState === EventSource.OPEN) load.run()
    }, REFRESH)
    document.addEventListener('visibilitychange', onVisibility)
    onVisibility()
    return () => {
      document.removeEventListener('visibilitychange', onVisibility)
      clearInterval(fallback)
      clearInterval(refresh)
      load.stop()
      disconnect()
    }
  }, [client])

  return <LiveContext.Provider value={state}>{children}</LiveContext.Provider>
}
