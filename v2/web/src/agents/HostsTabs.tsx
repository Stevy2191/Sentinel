import type { ReactNode } from 'react'
import { PageJoke } from '../feedback/PageJoke'
import { Link } from 'react-router'
import { usePageTitle } from '../app/page-title'
import { useHostKinds } from '../host/host-kinds-list'
import { cx } from '../ui'
import { Chip } from '../ui/Chip'
import { useAgents } from './agents'

interface HostsTabsProps {
  at: 'hosts' | 'agents'
  /** How many hosts the filters leave, if there are any. */
  matching?: number
  /** At the right end of the row. */
  children?: ReactNode
}

/** The top of both parts of Hosts, each a page of its own. The tabs stand
 * where a page has its name, so the list begins right below. */
export function HostsTabs({ at, matching, children }: HostsTabsProps) {
  const title = at === 'hosts' ? 'Hosts' : 'Agents'
  usePageTitle(title)
  const waiting = useAgents().data?.filter((a) => a.state === 'waiting').length ?? 0
  const all = useHostKinds().data?.reduce((n, k) => n + k.hosts, 0)
  const count = all?.toLocaleString('en-US')
  const tab = (key: typeof at, label: string, to: string, mark?: ReactNode) => (
    <Link to={to} aria-current={key === at ? 'page' : undefined} className={cx('flex items-center gap-2 whitespace-nowrap border-b-2 px-3.5 py-1.5 text-base', key === at ? 'border-brand font-semibold text-fg' : 'border-transparent font-medium text-muted hover:text-fg')}>
      {label}
      {mark}
    </Link>
  )
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <h1 className="sr-only">{title}</h1>
      <nav aria-label="Parts of Hosts" className="flex gap-1 overflow-x-auto">
        {tab('hosts', 'All hosts', '/hosts', count !== undefined && <span className="rounded-full bg-raised px-2 py-0.5 text-xs font-medium tabular-nums text-muted">{matching === undefined ? count : `${matching.toLocaleString('en-US')} of ${count}`}</span>)}
        {tab('agents', 'Agents', '/hosts/agents', waiting > 0 && <Chip kind="warn">{waiting} waiting</Chip>)}
      </nav>
      <PageJoke />
      {children}
    </div>
  )
}
