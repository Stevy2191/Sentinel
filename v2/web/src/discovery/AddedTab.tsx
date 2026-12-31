import { Link } from 'react-router'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Time } from '../time/Time'
import { Button, type Column } from '../ui'
import { useAdded, type Added } from './discovery'

const COLUMNS: Column<Added>[] = [
  {
    key: 'host',
    header: 'Host',
    sortValue: (a) => a.host,
    render: (a) =>
      a.host_id === null ? (
        <span className="text-muted">{a.host} (deleted)</span>
      ) : (
        <Link to={`/hosts/${a.host_id}`} className="font-medium text-brand hover:underline">
          {a.host}
        </Link>
      ),
  },
  { key: 'address', header: 'Address', sortValue: (a) => a.address, render: (a) => <span className="font-mono">{a.address}</span> },
  { key: 'rule', header: 'Rule', sortValue: (a) => a.rule },
  { key: 'at', header: 'Added', sortValue: (a) => a.at, render: (a) => <Time at={a.at} style="relative" /> },
]

const FACETS: Facet<Added>[] = [
  { key: 'rule', label: 'Rule', of: (a) => ({ key: a.rule, name: a.rule }) },
  { key: 'there', label: 'Host', of: (a) => (a.host_id === null ? { key: 'deleted', name: 'Deleted' } : { key: 'there', name: 'In Sentinel' }) },
]
const SEARCH = (a: Added) => [a.host, a.address]
const NEWEST = { key: 'at', dir: 'desc' } as const

/** Hosts that rules added in the last 90 days. */
export function AddedTab({ onRules }: { onRules: () => void }) {
  const added = useAdded()
  if (added.error && !added.data) return <ErrorState error={added.error} what="the added hosts" onRetry={() => void added.refetch()} full />
  return (
    <SiftedTable
      facets={FACETS}
      search={SEARCH}
      placeholder="Host or address"
      label="Added automatically"
      columns={COLUMNS}
      rows={added.data ?? []}
      rowKey={(a) => `${a.address} ${a.at}`}
      loading={added.isPending}
      usual={NEWEST}
      empty={
        <EmptyState title="Nothing was added automatically" action={<Button onClick={onRules}>Add automatically</Button>}>
          Hosts that your rules add show here for 90 days.
        </EmptyState>
      }
    />
  )
}
