import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { applyTheme } from '../theme/theme'
import { PrefsContext, loadPrefs, savePrefs, type Prefs } from './prefs'

/** Holds the signed-in user's preferences and applies their theme. Mount
 * with the user's id; a different user gets their own. */
export function PrefsProvider({ userId, children }: { userId: number; children: ReactNode }) {
  const [state, setState] = useState(() => ({ userId, prefs: loadPrefs(userId) }))
  if (state.userId !== userId) setState({ userId, prefs: loadPrefs(userId) })
  const { prefs } = state

  useEffect(() => applyTheme(prefs.theme), [prefs.theme])

  const update = useCallback(
    (change: Partial<Prefs>) => {
      // Read back first: another tab may have changed something else.
      const next = { ...loadPrefs(userId), ...change }
      savePrefs(userId, next)
      setState({ userId, prefs: next })
    },
    [userId],
  )

  const value = useMemo(() => ({ prefs, update }), [prefs, update])
  return <PrefsContext.Provider value={value}>{children}</PrefsContext.Provider>
}
