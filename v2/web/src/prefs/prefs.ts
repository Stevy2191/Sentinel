import { createContext, useContext } from 'react'
import type { ServerLook, StoredPrefs } from '../api/types'
import type { ThemeChoice } from '../theme/theme'

/** What each person can choose for themselves, with defaults filled in. */
export interface Prefs {
  theme: ThemeChoice
  /** IANA name, or null for the server's time zone. */
  timeZone: string | null
  /** The page to open after signing in, or null for their roles' one. */
  startPage: string | null
  /** Jokes: see feedback/fun.ts. */
  fun: boolean
  /** Sidebar groups the user folded; all are open by default. */
  closedGroups: string[]
  /** The Getting started card, until it is hidden. */
  gettingStarted: boolean
  /** The Overview page they chose, or null for Sentinel's. */
  overviewPage: number | null
}

export interface PrefsApi {
  prefs: Prefs
  /** Shows a change at once and saves it; says so if saving fails. */
  update: (change: Partial<Prefs>) => void
  /** Saves a change first, then shows it. For forms with a Save button. */
  save: (change: Partial<Prefs>) => Promise<void>
}

export const PrefsContext = createContext<PrefsApi | null>(null)

export function usePrefs(): PrefsApi {
  const api = useContext(PrefsContext)
  if (!api) throw new Error('usePrefs must be used inside <PrefsProvider>')
  return api
}

/** Whether jokes are on; also outside the session gate, where they are. */
export function useFun(): boolean {
  return useContext(PrefsContext)?.prefs.fun ?? true
}

export function fromStored(stored: StoredPrefs, server: ServerLook): Prefs {
  return {
    theme: stored.theme ?? server.theme,
    timeZone: stored.time_zone,
    startPage: stored.start_page,
    fun: stored.fun ?? server.fun,
    closedGroups: stored.closed_groups ?? [],
    gettingStarted: stored.getting_started ?? true,
    overviewPage: stored.overview_page ?? null,
  }
}

/** The change as the server wants it; a default is stored as "not picked",
 * but where an administrator sets the default, the choice itself. */
export function toStored(change: Partial<Prefs>): Partial<StoredPrefs> {
  const out: Partial<StoredPrefs> = {}
  if (change.theme !== undefined) out.theme = change.theme
  if (change.timeZone !== undefined) out.time_zone = change.timeZone
  if (change.startPage !== undefined) out.start_page = change.startPage
  if (change.fun !== undefined) out.fun = change.fun
  if (change.closedGroups !== undefined) out.closed_groups = change.closedGroups.length > 0 ? change.closedGroups : null
  if (change.gettingStarted !== undefined) out.getting_started = change.gettingStarted ? null : false
  if (change.overviewPage !== undefined) out.overview_page = change.overviewPage
  return out
}
