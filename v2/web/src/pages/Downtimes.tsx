import { useMemo, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { appliesTo, covers, type Downtime, type DowntimePage } from '../downtime/downtime'
import { DowntimeDialog } from '../downtime/DowntimeDialog'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { StateChip } from '../downtime/StateChip'
import { When } from '../downtime/When'
import { EmptyState } from '../feedback/EmptyState'
import { DataTable, type DataColumn } from '../list/DataTable'
import { HostFilter, SearchFilter, SelectFilter } from '../list/Filters'
import { listQuery, useListState } from '../list/list-state'
import { useWide } from '../list/narrow'
import { LIVE } from '../live/live'
import { Button } from '../ui'

const FILTERS = ['q', 'state', 'host_id'] as const
const NO_SORTS: string[] = []
const CURRENT = 'active,upcoming'
const STATES = [
  { value: 'ended', label: 'past' },
  { value: 'active,upcoming,ended', label: 'all' },
]

/** Planned work, during which nobody is told of problems. */
export function Downtimes() {
  const { state, setFilters, setSort, setPage, setAll } = useListState(FILTERS, NO_SORTS)
  const mayPlan = can(useMe(), 'problems.act')
  const wide = useWide()
  const [adding, setAdding] = useState(false)
  const [shown, setShown] = useState<Downtime | null>(null)
  const f = state.filters
  const query = listQuery({ ...state, filters: { ...f, state: f.state || CURRENT } })
  const downtimes = useQuery({
    queryKey: ['downtimes', 'list', query],
    queryFn: ({ signal }) => api<DowntimePage>('GET', `/downtimes?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const columns = useMemo<DataColumn<Downtime>[]>(
    () => [
      {
        key: 'reason',
        header: 'Reason',
        fixed: true,
        className: 'w-1/3',
        render: (d) => (
          <>
            {d.state !== 'upcoming' && (
              <>
                <StateChip state={d.state} />{' '}
              </>
            )}
            <button type="button" onClick={() => setShown(d)} className="break-words text-left font-medium text-brand hover:underline">
              {d.reason}
            </button>
          </>
        ),
      },
      {
        key: 'for',
        header: 'Applies to',
        className: 'w-1/3',
        render: (d) => (
          <span className="break-words">
            {appliesTo(d)}
            {covers(d) && <span className="text-muted"> ({covers(d)})</span>}
          </span>
        ),
      },
      { key: 'when', header: 'When', render: (d) => <When of={d} /> },
      { key: 'by', header: 'By', render: (d) => <span className="break-words">{d.by}</span> },
    ],
    [],
  )
  const filtered = Object.values(f).some(Boolean)
  return (
    <div className="flex h-full flex-col gap-4">
      <PageHeader
        title="Downtimes"
        actions={
          mayPlan && (
            <Button variant="primary" onClick={() => setAdding(true)}>
              + Schedule downtime
            </Button>
          )
        }
      />
      <div className="flex flex-wrap items-center gap-2" role="search" aria-label="Filter the downtimes">
        <SearchFilter value={f.q} onChange={(q) => setFilters({ q })} placeholder="Reason, host, person" />
        <SelectFilter label="Show" none="active and upcoming" value={f.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        <HostFilter id={f.host_id} onClear={() => setFilters({ host_id: '' })} clear="Show the downtimes of all hosts" />
      </div>
      <div className="flex min-h-72 flex-1 gap-5">
        <div className="min-w-0 flex-1">
          <DataTable
            label="Downtimes"
            noun="downtimes"
            columns={columns}
            hidden={[]}
            rows={downtimes.data?.items}
            total={downtimes.data?.total}
            rowKey={(d) => d.id}
            sort={null}
            onSort={setSort}
            page={state.page}
            onPage={setPage}
            error={downtimes.error}
            onRetry={() => void downtimes.refetch()}
            stale={downtimes.isPlaceholderData}
            empty={
              downtimes.data && downtimes.data.total > 0 ? (
                <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
              ) : filtered ? (
                <EmptyState title="Nothing matches" action={<Button onClick={() => setAll('')}>Clear the filters</Button>} />
              ) : (
                <EmptyState title="No downtime is planned" />
              )
            }
          />
        </div>
        {adding && wide && (
          <div className="w-[30rem] shrink-0">
            <DowntimeForm card onClose={() => setAdding(false)} />
          </div>
        )}
      </div>
      {adding && !wide && <DowntimeForm onClose={() => setAdding(false)} />}
      {shown && <DowntimeDialog of={shown} onClose={() => setShown(null)} />}
    </div>
  )
}
