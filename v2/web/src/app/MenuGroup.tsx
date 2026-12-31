import { useId, type ReactNode } from 'react'
import { NavIcon, type MenuIcon } from './NavIcon'
import { cx } from '../ui'

interface MenuGroupProps {
  name: string
  icon: MenuIcon
  /** The page that is open is in here. */
  here: boolean
  open: boolean
  onToggle: () => void
  /** What shows beside its name while it is folded. */
  folded?: ReactNode
  /** Its `<li>`s. */
  children: ReactNode
}

/** A group in a menu: large with an icon, its items small and indented on a
 * line, so the two never look alike. The sidebar and every `SubMenu` use it. */
export function MenuGroup({ name, icon, here, open, onToggle, folded, children }: MenuGroupProps) {
  const id = useId()
  return (
    <div>
      <button type="button" onClick={onToggle} aria-expanded={open} aria-controls={id} className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-sm font-semibold text-fg hover:bg-raised">
        <NavIcon of={icon} className={cx('h-5 w-5 shrink-0', here ? 'text-fg' : 'text-muted')} />
        <span className="flex-1 text-left">{name}</span>
        {!open && folded}
        <svg aria-hidden viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" className={cx('h-4 w-4 shrink-0 text-muted transition-transform', !open && '-rotate-90')}>
          <path d="m5.5 8 4.5 4.5L14.5 8" />
        </svg>
      </button>
      <ul id={id} hidden={!open} className="ml-[1.125rem] mt-0.5 space-y-0.5 pl-2.5">
        {children}
      </ul>
    </div>
  )
}
