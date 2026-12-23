import { NavLink } from 'react-router'
import { mayOpen, useMe } from '../auth/session'
import { OpenBadge } from '../problems/OpenCounts'
import { usePrefs } from '../prefs/prefs'
import { cx } from '../ui'
import { Logo } from './Logo'
import { NAV_GROUPS, PAGES } from './pages'

/** Every page, by group. All groups start open; the list scrolls on its own.
 * Folding a group is remembered. */
export function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const me = useMe()
  const { prefs, update } = usePrefs()

  const toggle = (group: string) =>
    update({
      closedGroups: prefs.closedGroups.includes(group)
        ? prefs.closedGroups.filter((g) => g !== group)
        : [...prefs.closedGroups, group],
    })

  return (
    <div className="flex h-full flex-col bg-surface">
      <div className="flex h-14 shrink-0 items-center gap-2 px-4">
        <Logo />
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
                className="flex w-full items-center justify-between rounded px-2 py-1 text-xs font-semibold uppercase tracking-wider text-muted hover:text-fg"
              >
                {group}
                <span aria-hidden>{open ? '–' : '+'}</span>
              </button>
              <ul id={id} hidden={!open} className="mt-1 space-y-0.5">
                {pages.map((p) => (
                  <li key={p.path}>
                    <NavLink
                      to={p.path}
                      end={p.path === '/'}
                      onClick={onNavigate}
                      className={({ isActive }) =>
                        cx(
                          'flex items-center justify-between rounded-md px-3 py-1.5 text-sm transition-colors',
                          isActive ? 'bg-nav-active font-medium text-fg' : 'text-fg/90 hover:bg-raised',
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
