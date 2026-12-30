import { useSyncExternalStore } from 'react'
import { assetsIn, isOtherBuild } from './assets'

// Whether the server has another web app than the one in this tab. Outside
// React, because a page whose code is gone needs it too.

/** What this tab was started from, read before pages add their own. */
const mine = assetsIn(document.documentElement.outerHTML)

let updated = false
const listeners = new Set<() => void>()

/** Asks the server which web app it has. Never throws: without an answer,
 * what was known stays. */
export async function checkForUpdate(): Promise<void> {
  try {
    const res = await fetch('/', { cache: 'no-store', credentials: 'same-origin', headers: { Accept: 'text/html' } })
    if (!res.ok || res.redirected) return
    const now = isOtherBuild(await res.text(), mine)
    if (now === updated) return
    updated = now
    listeners.forEach((l) => l())
  } catch {
    // Not reachable right now; the next connection asks again.
  }
}

const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => void listeners.delete(listener)
}

/** Sentinel was updated since this tab was loaded. */
export const useUpdated = () => useSyncExternalStore(subscribe, () => updated)

/** Loads this address again, with the new web app. Only ever on a click:
 * what is typed into a form is lost. */
export const reload = () => window.location.reload()

/** An update takes away the files of the pages this tab has not opened yet. */
export const watchMissingFiles = () => window.addEventListener('vite:preloadError', () => void checkForUpdate())

/** Until `public/sw.js` has replaced the worker that Sentinel 1 left in some
 * browsers, that one answers for the server. Ask again once it is gone. */
export const watchOldWorker = () => {
  if ('serviceWorker' in navigator) navigator.serviceWorker.addEventListener('controllerchange', () => void checkForUpdate())
}
