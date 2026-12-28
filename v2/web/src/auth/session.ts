import { createContext, useContext } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Me, Permission } from '../api/types'
import { PAGES, type PageDef } from '../app/pages'

export const MeContext = createContext<Me | null>(null)

/** The signed-in user. Only inside the session gate. */
export function useMe(): Me {
  const me = useContext(MeContext)
  if (!me) throw new Error('useMe must be used inside <SessionGate>')
  return me
}

/** Whether the user holds a permission anywhere. Only decides what is shown:
 * the server checks every request itself. */
export function can(me: Me, permission: Permission): boolean {
  return me.access.admin || me.access.permissions.includes(permission)
}

/** Whether a page is there for them, in the page list and at its address. */
export function mayOpen(me: Me, page: Pick<PageDef, 'permission' | 'admin'>): boolean {
  return (!page.admin || me.access.admin) && (!page.permission || can(me, page.permission))
}

/** The page their roles open after signing in; null: the Overview, also when
 * they may not see that page. */
export function roleStartPage(me: Me): string | null {
  const path = openable(me, me.access.start_page)
  return path === '/' ? null : path
}

/** The page to open after signing in: their own choice, or their roles'. */
export function startPage(me: Me): string {
  return openable(me, me.preferences.start_page) ?? roleStartPage(me) ?? '/'
}

function openable(me: Me, path: string | null): string | null {
  return PAGES.some((p) => p.path === path && mayOpen(me, p)) ? path : null
}

/** Whether they hold it on every host they can see, not only on some host
 * groups. Folders, rules and tags reach any host, so those take this. */
export function canEverywhere(me: Me, permission: Permission): boolean {
  return me.access.admin || me.access.grants.some((g) => g.everywhere && g.permissions.includes(permission))
}

/** Signs out and forgets everything this browser tab had loaded. */
export function useSignOut() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api<void>('POST', '/auth/sign-out'),
    onSuccess: () => {
      // A full page load: nothing of the old session stays in memory.
      client.clear()
      window.location.assign('/login')
    },
  })
}

/** Where to go after signing in: a path on this site, never another one. */
export function safeNext(next: string | null): string {
  if (!next || !next.startsWith('/')) return '/'
  try {
    const url = new URL(next, 'http://sentinel.invalid')
    if (url.origin !== 'http://sentinel.invalid') return '/'
    const path = url.pathname + url.search + url.hash
    return path.startsWith('//') || url.pathname === '/login' ? '/' : path
  } catch {
    return '/'
  }
}
