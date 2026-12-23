import { createContext, useContext } from 'react'
import { storedTheme, type ThemeChoice } from '../theme/theme'

/** What each person can choose for themselves. */
export interface Prefs {
  theme: ThemeChoice
  /** IANA name, or null for the server's time zone. */
  timeZone: string | null
  /** Jokes in loading messages and the 404 page. */
  fun: boolean
  /** Sidebar groups the user folded; all are open by default. */
  closedGroups: string[]
}

export interface PrefsApi {
  prefs: Prefs
  update: (change: Partial<Prefs>) => void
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

const key = (userId: number) => `sentinel.prefs.${userId}`

export function loadPrefs(userId: number): Prefs {
  const defaults: Prefs = { theme: storedTheme(), timeZone: null, fun: true, closedGroups: [] }
  try {
    const raw = JSON.parse(localStorage.getItem(key(userId)) ?? '{}') as Partial<Prefs>
    return {
      theme: raw.theme === 'dark' || raw.theme === 'light' || raw.theme === 'system' ? raw.theme : defaults.theme,
      timeZone: typeof raw.timeZone === 'string' ? raw.timeZone : null,
      fun: raw.fun !== false,
      closedGroups: Array.isArray(raw.closedGroups) ? raw.closedGroups.filter((g) => typeof g === 'string') : [],
    }
  } catch {
    return defaults
  }
}

export function savePrefs(userId: number, prefs: Prefs): void {
  localStorage.setItem(key(userId), JSON.stringify(prefs))
}
