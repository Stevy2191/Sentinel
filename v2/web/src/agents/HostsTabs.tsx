import { Link } from 'react-router'
import { cx } from '../ui'
import { Chip } from '../ui/Chip'
import { useAgents } from './agents'

/** The parts of Hosts. Each is a page of its own. */
export function HostsTabs({ at }: { at: 'hosts' | 'agents' }) {
  const waiting = useAgents().data?.filter((a) => a.state === 'waiting').length ?? 0
  const tab = (key: typeof at, label: string, to: string) => (
    <Link to={to} aria-current={key === at ? 'page' : undefined} className={cx('flex items-center gap-2 whitespace-nowrap border-b-2 px-4 py-2 text-sm font-medium', key === at ? 'border-brand text-fg' : 'border-transparent text-muted hover:text-fg')}>
      {label}
      {key === 'agents' && waiting > 0 && <Chip kind="warn">{waiting} waiting</Chip>}
    </Link>
  )
  return (
    <nav aria-label="Parts of Hosts" className="flex gap-1 overflow-x-auto border-b border-line">
      {tab('hosts', 'All hosts', '/hosts')}
      {tab('agents', 'Agents', '/hosts/agents')}
    </nav>
  )
}
