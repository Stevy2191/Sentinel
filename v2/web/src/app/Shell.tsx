import { useEffect, useRef, useState } from 'react'
import { Outlet, useLocation, useMatches, useNavigation } from 'react-router'
import { ApiError } from '../api/client'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import type { PageHandle } from './pages'
import { Sidebar } from './Sidebar'
import { TopBar } from './TopBar'

/** Sidebar, top bar and the page. On a phone the sidebar slides over. */
export function Shell() {
  const [drawer, setDrawer] = useState(false)
  const dialog = useRef<HTMLDialogElement>(null)
  const main = useRef<HTMLElement>(null)
  const { pathname } = useLocation()
  const me = useMe()
  const denied = useMatches().some((m) => {
    const needs = (m.handle as PageHandle | undefined)?.page.permission
    return needs !== undefined && !can(me, needs)
  })
  const loading = useNavigation().state === 'loading'
  const first = useRef(true)

  useEffect(() => {
    const d = dialog.current
    if (!d) return
    if (drawer && !d.open) d.showModal()
    if (!drawer && d.open) d.close()
  }, [drawer])

  // A new page starts at its top, with the keyboard in it.
  useEffect(() => {
    if (first.current) {
      first.current = false
      return
    }
    main.current?.scrollTo(0, 0)
    main.current?.focus({ preventScroll: true })
  }, [pathname])

  return (
    <div className="flex h-full">
      <a href="#main" className="sr-only focus:not-sr-only focus:absolute focus:left-2 focus:top-2 focus:z-50 focus:rounded focus:bg-primary focus:px-3 focus:py-2 focus:text-on-primary">
        Skip to the page
      </a>
      <aside className="hidden w-60 shrink-0 border-r border-line lg:block">
        <Sidebar />
      </aside>
      <dialog
        ref={dialog}
        aria-label="Pages"
        onClose={() => setDrawer(false)}
        onClick={(e) => {
          if (e.target === e.currentTarget) setDrawer(false)
        }}
        className="m-0 h-full max-h-none w-64 border-r border-line bg-surface p-0 text-fg backdrop:bg-black/60 lg:hidden"
      >
        {drawer && <Sidebar onNavigate={() => setDrawer(false)} />}
      </dialog>
      <div className="relative flex min-w-0 flex-1 flex-col">
        {loading && <div className="absolute inset-x-0 top-0 h-0.5 animate-pulse bg-brand" role="progressbar" aria-label="Loading the page" />}
        <TopBar onMenu={() => setDrawer(true)} />
        <main id="main" ref={main} tabIndex={-1} className="min-h-0 flex-1 overflow-y-auto p-4 outline-none focus-visible:ring-0 focus-visible:ring-offset-0 lg:p-7">
          {denied ? (
            <ErrorState error={new ApiError(403, 'forbidden', 'Ask an administrator if you need it.')} what="this page" />
          ) : (
            <Outlet />
          )}
        </main>
      </div>
    </div>
  )
}
