import { Link } from 'react-router'
import { usePrefs } from '../prefs/prefs'
import { MenuGroup } from './MenuGroup'
import { menuItemClass } from './menu-item'
import type { MenuIcon } from './NavIcon'

export interface SubMenuGroup {
  name: string
  icon: MenuIcon
  items: Array<{ key: string; name: string; to: string; count?: number }>
}

interface SubMenuProps {
  /** For screen readers, and to remember which groups are folded. */
  label: string
  groups: SubMenuGroup[]
  current?: string
}

/** The menu of a page that has pages of its own. Every such menu is this one,
 * so they all look and fold like the sidebar. */
export function SubMenu({ label, groups, current }: SubMenuProps) {
  const { prefs, update } = usePrefs()
  const toggle = (key: string) => update({ closedGroups: prefs.closedGroups.includes(key) ? prefs.closedGroups.filter((g) => g !== key) : [...prefs.closedGroups, key] })
  return (
    <nav aria-label={label} className="grid shrink-0 grid-cols-2 content-start gap-x-1 gap-y-3 overflow-y-auto rounded-xl border border-line bg-surface p-2.5 md:grid-cols-4 lg:w-60 lg:grid-cols-1">
      {groups.map((g) => {
        const key = `${label}/${g.name}`
        return (
          <MenuGroup key={g.name} name={g.name} icon={g.icon} here={g.items.some((i) => i.key === current)} open={!prefs.closedGroups.includes(key)} onToggle={() => toggle(key)}>
            {g.items.map((i) => (
              <li key={i.key}>
                <Link to={i.to} aria-current={i.key === current ? 'page' : undefined} className={menuItemClass(i.key === current)}>
                  {i.name}
                  {!!i.count && <span className="tabular-nums">{i.count}</span>}
                </Link>
              </li>
            ))}
          </MenuGroup>
        )
      })}
    </nav>
  )
}
