import { Link } from 'react-router'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { type Column } from '../ui'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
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

const FACETS: Facet<Changed>[] = [{ key: 'what', label: 'What', of: (c) => (c.new > 0 && c.gone > 0 ? { key: 'both', name: 'New and gone' } : c.new > 0 ? { key: 'new', name: 'New' } : { key: 'gone', name: 'Gone' }) }]
const SEARCH = (c: Changed) => [c.host]
const BY_HOST = { key: 'host', dir: 'asc' } as const

/** Hosts whose device has something new, or lost something. */
export function ChangesTab() {
  const changed = useChanged()
  if (changed.error && !changed.data) return <ErrorState error={changed.error} what="the changes" onRetry={() => void changed.refetch()} full />
  return <SiftedTable facets={FACETS} search={SEARCH} placeholder="Host" label="Service changes" columns={COLUMNS} rows={changed.data ?? []} rowKey={(c) => String(c.host_id)} loading={changed.isPending} usual={BY_HOST} empty={<EmptyState title="No changes">Parts and sensors that a device gains or loses show here.</EmptyState>} />
}
