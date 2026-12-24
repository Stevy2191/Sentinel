import { NavLink } from 'react-router'
import { mayOpen, useMe } from '../auth/session'
import { OpenBadge } from '../problems/OpenCounts'
import { usePrefs } from '../prefs/prefs'
import { cx } from '../ui'
import { useCurrentPage } from './current-page'
import { Logo } from './Logo'
import { NavIcon } from './NavIcon'
import { groupOf, NAV_GROUPS, PAGES } from './pages'

/** Every page, by group. All groups start open; the list scrolls on its own.
 * Folding a group is remembered. Groups are large with an icon, their pages
 * small and indented on a line, so the two never look alike. */
export function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const me = useMe()
  const { prefs, update } = usePrefs()

  const here = groupOf(useCurrentPage())

  const toggle = (group: string) =>
    update({
      closedGroups: prefs.closedGroups.includes(group)
        ? prefs.closedGroups.filter((g) => g !== group)
        : [...prefs.closedGroups, group],
    })

  return (
    <div className="flex h-full flex-col bg-surface">
      <div className="flex h-14 shrink-0 items-center gap-2 px-4">
        <Logo alive={me.server.eye} />
        <span className="rounded-md border border-line px-1.5 py-0.5 text-xs text-muted">v2</span>
      </div>
      <nav aria-label="Pages" className="min-h-0 flex-1 overflow-y-auto px-2 pb-4">
        {NAV_GROUPS.map((group) => {
          const pages = PAGES.filter((p) => p.group === group && mayOpen(me, p))
          if (pages.length === 0) return null
          const open = !prefs.closedGroups.includes(group)
          const id = `nav-${group.toLowerCase()}`
          return (
            <div key={group} className="pt-3">
              <button
                type="button"
                onClick={() => toggle(group)}
                aria-expanded={open}
                aria-controls={id}
                className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-[15px] font-semibold text-fg hover:bg-raised"
              >
                <NavIcon group={group} className={cx('h-5 w-5 shrink-0', group === here ? 'text-brand' : 'text-muted')} />
                <span className="flex-1 text-left">{group}</span>
                <svg aria-hidden viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" className={cx('h-4 w-4 shrink-0 text-muted transition-transform', !open && '-rotate-90')}>
                  <path d="m5.5 8 4.5 4.5L14.5 8" />
                </svg>
              </button>
              <ul id={id} hidden={!open} className="ml-[1.125rem] mt-0.5 space-y-0.5 border-l border-line pl-2.5">
                {pages.map((p) => (
                  <li key={p.path}>
                    <NavLink
                      to={p.path}
                      end={p.path === '/'}
                      onClick={onNavigate}
                      className={({ isActive }) =>
                        cx(
                          'flex items-center justify-between rounded-md px-2.5 py-1 text-[13px] leading-5 transition-colors',
                          isActive ? 'bg-nav-active font-medium text-fg' : 'text-muted hover:bg-raised hover:text-fg',
                        )
                      }
                    >
                      {p.title}
                      {p.path === '/problems' && <OpenBadge />}
                    </NavLink>
                  </li>
                ))}
              </ul>
            </div>
          )
        })}
      </nav>
    </div>
  )
}
