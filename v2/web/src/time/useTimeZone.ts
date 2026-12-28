import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { EffectiveSetting } from '../api/types'
import { usePrefs } from '../prefs/prefs'
import { pickZone } from './format'

/** The server's time zone: the one set on "All hosts". People limited to a
 * site cannot read it, so there may be none. */
export function useServerTimeZone(): string | null {
  const settings = useQuery({
    queryKey: ['folders', 1, 'settings'],
    queryFn: ({ signal }) => api<EffectiveSetting[]>('GET', '/folders/1/settings', undefined, signal),
    staleTime: 10 * 60_000,
  })
  const value = settings.data?.find((s) => s.key === 'time_zone')?.value
  return typeof value === 'string' ? value : null
}

/** The one time zone every page shows. */
export function useTimeZone(): string {
  const { prefs } = usePrefs()
  const server = useServerTimeZone()
  return pickZone(prefs.timeZone, server)
}
