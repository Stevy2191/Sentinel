import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { KINDS, OUTCOMES, type Delivery, type DeliveryPage } from '../alerts/media'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { SearchFilter, SelectFilter } from '../list/Filters'
import { listQuery, useListState, writeList } from '../list/list-state'
import { LIVE } from '../live/live'
import { Time } from '../time/Time'
import { Button, buttonClass } from '../ui'
import { Chip } from '../ui/Chip'

const FILTERS = ['q', 'state', 'problem_id'] as const
const SORTS = ['at', 'problem', 'action', 'to', 'state']
const STATES = (['sent', 'failed', 'queued', 'canceled'] as const).map((value) => ({ value, label: OUTCOMES[value].word.toLowerCase() }))

const COLUMNS: DataColumn<Delivery>[] = [
  { key: 'at', sortable: true, header: 'Time', phone: 'small', fixed: true, className: 'w-36', render: (d) => <Time at={d.at} /> },
  {
    key: 'problem',
    sortable: true,
    header: 'Problem',
    phone: 'title',
    fixed: true,
    opens: true,
    render: (d) => (
      <span className="break-words">
        {KINDS[d.kind] && <span className="text-muted">{KINDS[d.kind]}{d.problem && ': '}</span>}
        {d.problem_id !== null ? (
          <Link to={`/problems/${d.problem_id}`} className="font-medium text-brand hover:underline">
            {d.problem}
          </Link>
        ) : (
          d.problem
        )}
      </span>
    ),
  },
  { key: 'action', sortable: true, header: 'Action, step', blank: (d) => !d.action && !d.step, className: 'w-1/6', render: (d) => <span className="break-words">{[d.action, d.step].filter(Boolean).join(', ') || <span className="text-muted">—</span>}</span> },
  {
    key: 'to',
    sortable: true,
    header: 'To',
    className: 'w-1/4',
    render: (d) => (
      <>
        <span className="block break-words">{d.recipient}</span>
        <span className="block text-xs [overflow-wrap:anywhere] text-muted">
          {d.channel} · {d.address}
        </span>
      </>
    ),
  },
  {
    key: 'state',
    sortable: true,
    header: 'Outcome',
    phone: 'line',
    className: 'w-1/4',
    render: (d) => {
      const { word, icon, kind } = OUTCOMES[d.state]
      return (
        <>
          <Chip kind={kind}>
            <span aria-hidden>{icon}</span> {word}
            {d.attempts > 1 && ` after ${d.attempts} tries`}
          </Chip>
          {d.answer && <span className="mt-0.5 block break-words text-xs text-muted">{d.answer}</span>}
        </>
      )
    },
  },
]

/** Every message to people: to whom, by what, and what came of it. */
export function DeliveryLog() {
  const { state, setFilters, setSort, sortBy, setPage, setAll } = useListState(FILTERS, SORTS)
  const f = state.filters
  const query = listQuery(state)
  const log = useQuery({
    queryKey: ['delivery-log', query],
    queryFn: ({ signal }) => api<DeliveryPage>('GET', `/delivery-log?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    // Sending changes no host, so nothing else says that there is news.
    refetchInterval: 15_000,
    meta: LIVE,
  })
  const csv = writeList(state).toString()
  const filtered = Object.values(f).some(Boolean)
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Delivery log"
        actions={
          <a href={`/api/v2/delivery-log.csv?${csv}`} download className={buttonClass()}>
            Export CSV
          </a>
        }
      />
      <div className="flex flex-wrap items-center gap-2" role="search" aria-label="Filter the messages">
        <SearchFilter value={f.q} onChange={(q) => setFilters({ q })} placeholder="Host, person, action" />
        <SelectFilter label="Outcome" value={f.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        {f.problem_id && (
          <button type="button" onClick={() => setFilters({ problem_id: '' })} aria-label="Show the messages about all problems" className="flex h-10 items-center gap-2 rounded-md bg-nav-active px-3 text-sm hover:bg-nav-active/80">
            One problem <span aria-hidden>✕</span>
          </button>
        )}
        <ListSort columns={COLUMNS} sort={state.sort} onSort={sortBy} />
      </div>
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Messages"
          noun="messages"
          columns={COLUMNS}
          hidden={[]}
          rows={log.data?.items}
          total={log.data?.total}
          rowKey={(d) => d.id}
          sort={state.sort}
          onSort={setSort}
          page={state.page}
          onPage={setPage}
          error={log.error}
          onRetry={() => void log.refetch()}
          stale={log.isPlaceholderData}
          empty={
            log.data && log.data.total > 0 ? (
              <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
            ) : filtered ? (
              <EmptyState title="Nothing matches" action={<Button onClick={() => setAll('')}>Clear the filters</Button>} />
            ) : (
              <EmptyState title="No messages yet" joke="No news is good news." />
            )
          }
        />
      </div>
    </div>
  )
}
