import { Link } from 'react-router'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, Table, type Column } from '../ui'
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
  { key: 'address', header: 'Address', render: (a) => <span className="font-mono">{a.address}</span> },
  { key: 'rule', header: 'Rule', sortValue: (a) => a.rule },
  { key: 'at', header: 'Added', sortValue: (a) => a.at, render: (a) => <Time at={a.at} style="relative" /> },
]

/** Hosts that rules added in the last 90 days. */
export function AddedTab({ onRules }: { onRules: () => void }) {
  const added = useAdded()
  if (added.error && !added.data) return <ErrorState error={added.error} what="the added hosts" onRetry={() => void added.refetch()} full />
  return (
    <Table
      label="Added automatically"
      columns={COLUMNS}
      rows={added.data ?? []}
      rowKey={(a) => `${a.address} ${a.at}`}
      loading={added.isPending}
      initialSort={{ key: 'at', dir: 'desc' }}
      empty={
        <EmptyState title="Nothing was added automatically" action={<Button onClick={onRules}>Add automatically</Button>}>
          Hosts that your rules add show here for 90 days.
        </EmptyState>
      }
    />
  )
}
