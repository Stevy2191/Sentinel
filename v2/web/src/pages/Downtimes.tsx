import { useMemo, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { appliesTo, covers, type Downtime, type DowntimePage } from '../downtime/downtime'
import { DowntimeDialog } from '../downtime/DowntimeDialog'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { matches, split, summaryText, type Series, type Summary } from '../downtime/series'
import { SeriesDialog } from '../downtime/SeriesDialog'
import { SeriesWhen } from '../downtime/SeriesWhen'
import { StateChip } from '../downtime/StateChip'
import { When } from '../downtime/When'
import { EmptyState } from '../feedback/EmptyState'
import { DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { HostFilter, SearchFilter, SelectFilter } from '../list/Filters'
import { PAGE_SIZE, listQuery, useListState } from '../list/list-state'
import { useWide } from '../ui/narrow'
import { LIVE } from '../live/live'
import { Button, buttonClass, sortRows } from '../ui'

const FILTERS = ['q', 'state', 'host_id'] as const
const SORTS = ['reason', 'for', 'when', 'by']
/** As many as the server gives at once. */
const MOST = 500
const CURRENT = 'active,upcoming'
const STATES = [
  { value: 'ended', label: 'past' },
  { value: 'active,upcoming,ended', label: 'all' },
]

/** One downtime, or one that comes back. */
type Row = Downtime | Series
const comesBack = (r: Row): r is Series => 'repeats' in r

const SORT_VALUES = {
  reason: (r: Row) => r.reason,
  for: (r: Row) => appliesTo(r),
  when: (r: Row) => Date.parse((comesBack(r) ? r.next?.starts_at : r.starts_at) ?? '') || null,
  by: (r: Row) => r.by,
}

/** Planned work, during which nobody is told of problems. */
export function Downtimes() {
  const { state, setFilters, setSort, sortBy, setPage, setAll } = useListState(FILTERS, SORTS)
  const mayPlan = can(useMe(), 'problems.act')
  const wide = useWide()
  const [adding, setAdding] = useState(false)
  const [shown, setShown] = useState<Row | null>(null)
  const f = state.filters
  // A recurring one is one row, not one for each time to come. For one host,
  // the times themselves say more.
  // Sorted, what recurs has its place among the others, so all of them are
  // here. Past ones can be too many for that: the server sorts those.
  const grouped = f.state !== 'ended' && !f.host_id && !(state.sort && f.state)
  const here = grouped && state.sort !== null
  const all = useQuery({ queryKey: ['downtimes', 'series'], queryFn: ({ signal }) => api<Series[]>('GET', '/downtimes/series', undefined, signal), enabled: grouped, meta: LIVE })
  const series = useMemo(() => (grouped ? all.data?.filter((s) => matches(s, f.q)) : []), [grouped, all.data, f.q])
  const { mine, offset, limit } = split(state.page, PAGE_SIZE, series?.length ?? 0)
  const params = new URLSearchParams(listQuery({ ...state, filters: { ...f, state: f.state || CURRENT } }))
  if (grouped) params.set('single', 'true')
  params.set('limit', String(here ? MOST : Math.max(1, limit)))
  params.set('offset', String(here ? 0 : offset))
  const query = params.toString()
  const downtimes = useQuery({
    queryKey: ['downtimes', 'list', query],
    queryFn: ({ signal }) => api<DowntimePage>('GET', `/downtimes?${query}`, undefined, signal),
    enabled: series !== undefined,
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const [from, to] = mine
  const rows = useMemo(() => {
    if (!downtimes.data || !series) return undefined
    if (here && state.sort) {
      const all: Row[] = [...downtimes.data.items, ...series]
      return sortRows(all, SORT_VALUES[state.sort.key as keyof typeof SORT_VALUES], state.sort.dir).slice((state.page - 1) * PAGE_SIZE, state.page * PAGE_SIZE)
    }
    const items = downtimes.data.items.slice(0, limit)
    const begun = items.filter((d) => d.state === 'active')
    return [...begun, ...series.slice(from, to), ...items.filter((d) => d.state !== 'active')]
  }, [downtimes.data, series, from, to, limit, here, state.sort, state.page])
  const total = downtimes.data && series ? downtimes.data.total + series.length : undefined
  const summary = useQuery({ queryKey: ['downtimes', 'summary'], queryFn: ({ signal }) => api<Summary>('GET', '/downtimes/summary', undefined, signal), meta: LIVE })
  const failed = downtimes.error ?? all.error
  const columns = useMemo<DataColumn<Row>[]>(
    () => [
      {
        key: 'reason',
        sortable: true,
        header: 'Reason',
        phone: 'title',
        fixed: true,
        className: 'w-1/3',
        render: (d) => (
          <>
            {d.state !== 'upcoming' && !comesBack(d) && (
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
        sortable: true,
        header: 'Applies to',
        className: 'w-1/3',
        render: (d) => (
          <span className="break-words">
            {appliesTo(d)}
            {covers(d) && <span className="text-muted"> ({covers(d)})</span>}
          </span>
        ),
      },
      { key: 'when', sortable: true, header: 'When', render: (d) => (comesBack(d) ? <SeriesWhen of={d} next /> : <When of={d} />) },
      { key: 'by', sortable: true, header: 'By', render: (d) => <span className="break-words">{d.by}</span> },
    ],
    [],
  )
  const filtered = Object.values(f).some(Boolean)
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Downtimes"
        actions={
          <>
            <Link to="/downtimes/calendar" className={buttonClass()}>
              Calendar
            </Link>
            {mayPlan && (
              <Button variant="primary" onClick={() => setAdding(true)}>
                + Schedule downtime
              </Button>
            )}
          </>
        }
      />
      <div className="flex flex-wrap items-center gap-2" role="search" aria-label="Filter the downtimes">
        <SearchFilter value={f.q} onChange={(q) => setFilters({ q })} placeholder="Reason, host, person" />
        <SelectFilter label="Show" none="active and upcoming" value={f.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        <HostFilter id={f.host_id} onClear={() => setFilters({ host_id: '' })} clear="Show the downtimes of all hosts" />
        <ListSort columns={columns} sort={state.sort} onSort={sortBy} />
      </div>
      <div className="flex min-h-72 flex-1 gap-5">
        <div className="min-w-0 flex-1">
          <DataTable
            label="Downtimes"
            noun="downtimes"
            columns={columns}
            hidden={[]}
            rows={rows}
            total={total}
            rowKey={(d) => (comesBack(d) ? -d.id : d.id)}
            sort={state.sort}
            onSort={setSort}
            page={state.page}
            onPage={setPage}
            error={failed}
            onRetry={() => void Promise.all([downtimes.refetch(), grouped && all.refetch()])}
            stale={downtimes.isPlaceholderData}
            empty={
              total ? (
                <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
              ) : filtered ? (
                <EmptyState title="Nothing matches" action={<Button onClick={() => setAll('')}>Clear the filters</Button>} />
              ) : (
                <EmptyState title="No downtime is planned" joke="The servers will pick a moment themselves, then." />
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
      {summary.data && (
        <section aria-labelledby="past" className="rounded-lg light-edge bg-surface px-5 py-3 text-sm">
          <h2 id="past" className="mr-3 inline font-semibold">
            Past {summary.data.days} days
          </h2>
          <span className="text-muted">{summaryText(summary.data)}</span>
        </section>
      )}
      {adding && !wide && <DowntimeForm onClose={() => setAdding(false)} />}
      {shown && (comesBack(shown) ? <SeriesDialog id={shown.id} onClose={() => setShown(null)} /> : <DowntimeDialog of={shown} onClose={() => setShown(null)} />)}
    </div>
  )
}
