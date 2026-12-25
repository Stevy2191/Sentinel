import { cx } from '../ui'

/** How an item of a menu looks. */
export const menuItemClass = (active: boolean) =>
  cx('flex items-center justify-between gap-2 rounded-md px-2.5 py-1 text-[13px] leading-5 transition-colors', active ? 'bg-nav-active font-medium text-fg' : 'text-muted hover:bg-raised hover:text-fg')
