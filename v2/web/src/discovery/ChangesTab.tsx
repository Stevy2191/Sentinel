import { Link } from 'react-router'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Table, type Column } from '../ui'
import { useChanged, type Changed } from './discovery'

const COLUMNS: Column<Changed>[] = [
  {
    key: 'host',
    header: 'Host',
    sortValue: (c) => c.host,
    render: (c) => (
      <Link to={`/hosts/${c.host_id}?tab=data`} className="font-medium text-brand hover:underline">
        {c.host}
      </Link>
    ),
  },
  { key: 'new', header: 'New, not watched yet', align: 'right', sortValue: (c) => c.new },
  { key: 'gone', header: 'Gone, still watched', align: 'right', sortValue: (c) => c.gone },
]

/** Hosts whose device has something new, or lost something. */
export function ChangesTab() {
  const changed = useChanged()
  if (changed.error && !changed.data) return <ErrorState error={changed.error} what="the changes" onRetry={() => void changed.refetch()} full />
  return <Table label="Service changes" columns={COLUMNS} rows={changed.data ?? []} rowKey={(c) => String(c.host_id)} loading={changed.isPending} initialSort={{ key: 'host', dir: 'asc' }} empty={<EmptyState title="No changes">Parts and sensors that a device gains or loses show here.</EmptyState>} />
}
