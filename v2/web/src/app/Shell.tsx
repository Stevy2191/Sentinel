import { useEffect, useRef, useState } from 'react'
import { Outlet, useLocation, useNavigation } from 'react-router'
import { ApiError } from '../api/client'
import { mayOpen, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { HelpPanel } from '../help/HelpPanel'
import { CrumbContext, type Crumb } from './crumb'
import { NightWatch } from '../feedback/NightWatch'
import { useCurrentPage } from './current-page'
import { useScrollMemory } from './scroll-memory'
import { Sidebar } from './Sidebar'
import { TopBar } from './TopBar'

/** Sidebar, top bar and the page. On a phone the sidebar slides over. */
export function Shell() {
  const [drawer, setDrawer] = useState(false)
  const dialog = useRef<HTMLDialogElement>(null)
  const main = useRef<HTMLElement>(null)
  const { pathname, hash } = useLocation()
  const me = useMe()
  const page = useCurrentPage()
  const denied = page !== undefined && !mayOpen(me, page)
  const [crumb, setCrumb] = useState<Crumb | null>(null)
  const [help, setHelp] = useState(false)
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
    const el = main.current
    if (!el) return
    if (!hash) el.scrollTo(0, 0)
    // A page may have put the cursor in a field already.
    if (!el.contains(document.activeElement)) el.focus({ preventScroll: true })
    // Only for a new page: moving to a heading must not scroll back up.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathname])
  // After the above, so going back wins over starting at the top.
  useScrollMemory(main)

  return (
    <div className="flex h-full">
      <a href="#main" className="sr-only focus:not-sr-only focus:absolute focus:left-2 focus:top-2 focus:z-50 focus:rounded focus:bg-primary focus:px-3 focus:py-2 focus:text-on-primary">
        Skip to the page
      </a>
      <aside className="hidden w-60 shrink-0 border-r border-line lg:block">
        <Sidebar under={crumb?.under} />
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
        {drawer && <Sidebar under={crumb?.under} onNavigate={() => setDrawer(false)} />}
      </dialog>
      <div className="relative flex min-w-0 flex-1 flex-col">
        {loading && <div className="absolute inset-x-0 top-0 h-0.5 animate-pulse bg-brand" role="progressbar" aria-label="Loading the page" />}
        <TopBar crumb={crumb} helpOpen={help} onMenu={() => setDrawer(true)} onHelp={() => setHelp((h) => !h)} />
        <main id="main" ref={main} tabIndex={-1} className="min-h-0 flex-1 overflow-y-auto p-4 outline-none focus-visible:ring-0 focus-visible:ring-offset-0 lg:p-7 lg:has-[[data-full]]:pt-3.5 lg:has-[[data-full]]:pb-4">
          {denied ? (
            <ErrorState error={new ApiError(403, 'forbidden', 'Ask an administrator if you need it.')} what="this page" />
          ) : (
            <CrumbContext.Provider value={setCrumb}>
              <Outlet />
            </CrumbContext.Provider>
          )}
        </main>
      </div>
      <NightWatch />
      {help && <HelpPanel article={page?.help ?? 'getting-around'} onClose={() => setHelp(false)} />}
    </div>
  )
}
