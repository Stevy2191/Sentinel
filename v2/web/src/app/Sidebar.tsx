import { Link } from 'react-router'
import { WaitingBadge } from '../assistants/WaitingBadge'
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
 * Folding a group is remembered. `under`: the page to mark, when it is not
 * the usual one. */
export function Sidebar({ under, onNavigate }: { under?: string; onNavigate?: () => void }) {
  const me = useMe()
  const { prefs, update } = usePrefs()
  const poke = usePokes()
  const top = menuPageOf(useCurrentPage())
  // One item, also when the address starts like another one's.
  const marked = (path: string) => path === (under ?? top?.path)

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
      </div>
      <nav aria-label="Pages" className="min-h-0 flex-1 overflow-y-auto px-2 pb-4">
        {NAV_GROUPS.map((group) => {
          const pages = PAGES.filter((p) => p.group === group && mayOpen(me, p))
          if (pages.length === 0) return null
          return (
            <div key={group} className="pt-3">
              <MenuGroup name={group} icon={group} here={group === here} open={!prefs.closedGroups.includes(group)} onToggle={() => toggle(group)} folded={group === 'Configure' && me.access.admin && <WaitingBadge />}>
                {pages.map((p) => (
                  <li key={p.path}>
                    <Link to={p.path} onClick={onNavigate} aria-current={marked(p.path) ? 'page' : undefined} className={menuItemClass(marked(p.path))}>
                      {p.title}
                      {p.path === '/problems' && <OpenBadge />}
                      {p.path === '/outside' && <OpenBadge outside />}
                      {p.path === '/config/integrations' && me.access.admin && <WaitingBadge />}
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
