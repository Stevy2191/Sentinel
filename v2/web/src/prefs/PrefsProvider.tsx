import { useCallback, useEffect, useMemo, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { ME_KEY } from '../api/query-client'
import type { Me, ServerLook, StoredPrefs } from '../api/types'
import { applyTheme } from '../theme/theme'
import { useToast } from '../ui'
import { PrefsContext, fromStored, toStored, type Prefs } from './prefs'

/** The signed-in user's preferences: they come with `/auth/me` and are kept
 * on the server, so they are the same in every browser. */
export function PrefsProvider({ stored, server, children }: { stored: StoredPrefs; server: ServerLook; children: ReactNode }) {
  const client = useQueryClient()
  const toast = useToast()
  const prefs = useMemo(() => fromStored(stored, server), [stored, server])
  useEffect(() => applyTheme(prefs.theme), [prefs.theme])

  const show = useCallback(
    (change: Partial<StoredPrefs>) => client.setQueryData<Me>(ME_KEY, (me) => me && { ...me, preferences: { ...me.preferences, ...change } }),
    [client],
  )
  const save = useCallback(
    async (change: Partial<Prefs>) => {
      const body = toStored(change)
      await api('PATCH', '/auth/preferences', body)
      show(body)
    },
    [show],
  )
  const update = useCallback(
    (change: Partial<Prefs>) => {
      const body = toStored(change)
      // An answer already on its way would bring the old values back.
      void client.cancelQueries({ queryKey: ME_KEY })
      show(body)
      api('PATCH', '/auth/preferences', body).catch((e: Error) => {
        toast.push({ kind: 'error', title: 'Your choice was not saved', detail: e.message })
        void client.invalidateQueries({ queryKey: ME_KEY })
      })
    },
    [client, show, toast],
  )

  const value = useMemo(() => ({ prefs, update, save }), [prefs, update, save])
  return <PrefsContext.Provider value={value}>{children}</PrefsContext.Provider>
}
