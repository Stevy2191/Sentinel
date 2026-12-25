import { Link } from 'react-router'
import { cx } from '../ui'

const WAYS = [
  { key: 'one', label: 'One host', to: '/config/hosts/new' },
  { key: 'several', label: 'Several (paste or CSV)', to: '/config/hosts/several' },
  { key: 'scan', label: 'Scan a subnet', to: '/config/discovery?tab=scans&new' },
] as const

/** The ways to add hosts. Each is a page of its own. */
export function AddTabs({ at }: { at: 'one' | 'several' }) {
  return (
    <nav aria-label="Ways to add hosts" className="flex gap-1 overflow-x-auto border-b border-line">
      {WAYS.map((w) => (
        <Link key={w.key} to={w.to} aria-current={w.key === at ? 'page' : undefined} className={cx('whitespace-nowrap border-b-2 px-4 py-2 text-sm font-medium', w.key === at ? 'border-brand text-fg' : 'border-transparent text-muted hover:text-fg')}>
          {w.label}
        </Link>
      ))}
    </nav>
  )
}
