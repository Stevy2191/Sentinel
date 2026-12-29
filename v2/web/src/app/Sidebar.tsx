import { Link, useLocation } from 'react-router'
import { mayOpen, useMe } from '../auth/session'
import { OpenBadge } from '../problems/OpenCounts'
import { usePrefs } from '../prefs/prefs'
import { useCurrentPage } from './current-page'
import { Logo } from './Logo'
import { usePokes } from './use-pokes'
import { MenuGroup } from './MenuGroup'
import { menuItemClass } from './menu-item'
import { menuPageOf, NAV_GROUPS, PAGES } from './pages'

/** Every page, by group. All groups start open; the list scrolls on its own.
 * Folding a group is remembered. `under`: the page to mark, when the address
 * does not say it. */
export function Sidebar({ under, onNavigate }: { under?: string; onNavigate?: () => void }) {
  const me = useMe()
  const { prefs, update } = usePrefs()
  const { pathname } = useLocation()
  const poke = usePokes()
  const top = menuPageOf(useCurrentPage())
  const marked = (path: string) => (under ? path === under : path === '/' ? pathname === '/' : path === top?.path || pathname.startsWith(`${path}/`))

  const here = top?.group

  const toggle = (group: string) =>
    update({
      closedGroups: prefs.closedGroups.includes(group)
        ? prefs.closedGroups.filter((g) => g !== group)
        : [...prefs.closedGroups, group],
    })

  return (
    <div className="flex h-full flex-col bg-surface">
      <div className="flex h-14 shrink-0 items-center gap-2 px-4">
        <Logo alive={me.server.eye} onPoke={poke} />
        <span className="rounded-md border border-line px-1.5 py-0.5 text-xs text-muted">v2</span>
      </div>
      <nav aria-label="Pages" className="min-h-0 flex-1 overflow-y-auto px-2 pb-4">
        {NAV_GROUPS.map((group) => {
          const pages = PAGES.filter((p) => p.group === group && mayOpen(me, p))
          if (pages.length === 0) return null
          return (
            <div key={group} className="pt-3">
              <MenuGroup name={group} icon={group} here={group === here} open={!prefs.closedGroups.includes(group)} onToggle={() => toggle(group)}>
                {pages.map((p) => (
                  <li key={p.path}>
                    <Link to={p.path} onClick={onNavigate} aria-current={marked(p.path) ? 'page' : undefined} className={menuItemClass(marked(p.path))}>
                      {p.title}
                      {p.path === '/problems' && <OpenBadge />}
                      {p.path === '/outside' && <OpenBadge outside />}
                    </Link>
                  </li>
                ))}
              </MenuGroup>
            </div>
          )
        })}
      </nav>
    </div>
  )
}
