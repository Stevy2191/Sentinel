import { createContext, useContext } from 'react'

/** `live`: changes arrive as they happen. `waiting`: the connection is being
 * made (again); pages load anew every so often meanwhile. `paused`: the tab
 * is hidden. */
export type LiveState = 'live' | 'waiting' | 'paused'

export const LiveContext = createContext<LiveState>('waiting')
export const useLive = () => useContext(LiveContext)

/** Give a query this `meta` and it loads again whenever something changed. */
export const LIVE = { live: true } as const

/** How long to wait before connecting again: 2 s, doubling to a minute,
 * spread out so a restarted server is not hit by every tab at once. */
export function retryDelay(attempt: number, random = Math.random()): number {
  return Math.min(60_000, 2_000 * 2 ** attempt) * (0.5 + random / 2)
}

/** Runs `job` when asked, never twice at once and at most every `gap` ms. A
 * request while it runs (or rests) means one more run afterwards. */
export function paced(job: () => Promise<unknown>, gap: number) {
  let busy = false
  let again = false
  let stopped = false
  const run = async () => {
    if (stopped) return
    if (busy) {
      again = true
      return
    }
    busy = true
    again = false
    try {
      await job()
    } catch {
      // The query that failed shows its own error.
    }
    setTimeout(() => {
      busy = false
      if (again) void run()
    }, gap)
  }
  return {
    run: () => void run(),
    stop: () => {
      stopped = true
    },
  }
}
