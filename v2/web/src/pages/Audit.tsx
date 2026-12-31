import { useCallback, useState } from 'react'
import { keepPreviousData, useInfiniteQuery } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { actionText, KINDS, objectText, OUTCOMES, PERIODS, type AuditEntry } from '../audit/audit'
import { CheckDialog } from '../audit/CheckDialog'
import { detailText } from '../audit/details'
import { EntryDialog } from '../audit/EntryDialog'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FilterBar, SearchFilter, SelectFilter } from '../list/Filters'
import { ListSort } from '../list/DataTable'
import { nextSort } from '../list/list-state'
import { Time } from '../time/Time'
import { Button, buttonClass, ColumnEdge, cx, useColumnWidths, type SortState } from '../ui'
import { Chip } from '../ui/Chip'
import { STICKY_HEAD } from '../ui/sticky-head'

const PAGE = 100
const SORTS = [
  { key: 'at', header: 'When', sortable: true },
  { key: 'who', header: 'Who', sortable: true },
  { key: 'action', header: 'Action', sortable: true },
  { key: 'object', header: 'Object', sortable: true },
  { key: 'from', header: 'From', sortable: true },
]
const WEEK = '168'

// The table never scrolls sideways. Its columns share the width of its box
// (not of the window: the help panel takes some); in a narrow box, Who and
// From move under When, and Detail under Object.
const WIDE = 'hidden [@container(min-width:56rem)]:table-cell'
const NARROW = '[@container(min-width:56rem)]:hidden'

/** Who did what, when and from where. */
export function Audit() {
  const [params, setParams] = useSearchParams()
  const [shown, setShown] = useState<AuditEntry | null>(null)
  const [checking, setChecking] = useState(false)
  const set = useCallback(
    (key: string, value: string) =>
      setParams(
        (old) => {
          const next = new URLSearchParams(old)
          if (value) next.set(key, value)
          else next.delete(key)
          return next
        },
        // At once: a search typed meanwhile would undo the filter.
        { replace: true, flushSync: true },
      ),
    [setParams],
  )
  const search = useCallback((v: string) => set('q', v), [set])

  const period = params.get('period') ?? ''
  const query = new URLSearchParams()
  if (params.get('q')) query.set('search', params.get('q') ?? '')
  if (params.get('kind')) query.set('kind', params.get('kind') ?? '')
  if (params.get('result')) query.set('refused', 'true')
  if (period !== 'all') query.set('hours', period || WEEK)
  const sort: SortState | null = SORTS.some((c) => c.key === params.get('sort')) ? { key: params.get('sort') ?? '', dir: params.get('dir') === 'desc' ? 'desc' : 'asc' } : null
  if (sort) {
    query.set('sort', sort.key)
    query.set('dir', sort.dir)
  }
  const filter = query.toString()
  const sortBy = (to: SortState | null) =>
    setParams(
      (old) => {
        const next = new URLSearchParams(old)
        next.delete('sort')
        next.delete('dir')
        if (to) next.set('sort', to.key)
        if (to?.dir === 'desc') next.set('dir', 'desc')
        return next
      },
      { replace: true, flushSync: true },
    )
  const table = useColumnWidths('Audit log')
  const head = (key: string, className: string) => {
    const dir = sort?.key === key && sort.dir
    return (
      <th data-col={key} aria-label={SORTS.find((c) => c.key === key)?.header} className={cx(className, 'font-medium')} aria-sort={dir ? (dir === 'asc' ? 'ascending' : 'descending') : undefined}>
        <button type="button" onClick={() => sortBy(nextSort(sort, key))} className="group inline-flex items-center gap-1 hover:text-fg">
          {SORTS.find((c) => c.key === key)?.header}
          <span aria-hidden className={dir ? 'text-fg' : 'opacity-0 group-hover:opacity-50'}>
            {dir === 'desc' ? '▼' : '▲'}
          </span>
        </button>
        <ColumnEdge of={SORTS.find((c) => c.key === key)?.header ?? ''} />
      </th>
    )
  }

  const log = useInfiniteQuery({
    queryKey: ['audit', 'list', filter],
    queryFn: ({ pageParam, signal }) => api<AuditEntry[]>('GET', `/audit?limit=${PAGE}${filter && `&${filter}`}${pageParam ? `&${sort ? 'offset' : 'before'}=${pageParam}` : ''}`, undefined, signal),
    initialPageParam: 0,
    // Sorted, a new entry can come before the page: at worst one shows twice.
    getNextPageParam: (last, pages) => (last.length < PAGE ? undefined : sort ? pages.length * PAGE : last.at(-1)?.seq),
    placeholderData: keepPreviousData,
  })
  const rows = log.data?.pages.flat()

  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Audit log"
        actions={
          <>
            <Button onClick={() => setChecking(true)}>Check the log</Button>
            <a href={`/api/v2/audit/export.csv?${filter}`} download className={buttonClass()}>
              Export CSV
            </a>
          </>
        }
      />
      <FilterBar label="Filter the audit log" on={['kind', 'result', 'period'].filter((k) => params.get(k)).length} search={<SearchFilter value={params.get('q') ?? ''} onChange={search} placeholder="Who, what, object, IP" />}>
        <SelectFilter label="About" none="everything" value={params.get('kind') ?? ''} onChange={(v) => set('kind', v)} options={KINDS} />
        <SelectFilter label="Result" value={params.get('result') ?? ''} onChange={(v) => set('result', v)} options={[{ value: 'refused', label: 'failed or refused' }]} />
        <SelectFilter label="When" none="last 7 days" value={period} onChange={(v) => set('period', v)} options={PERIODS} />
        <ListSort columns={SORTS} sort={sort} onSort={sortBy} />
      </FilterBar>
      <div className={cx('flex-1 md:min-h-72 overflow-y-auto overflow-x-hidden rounded-lg [container-type:inline-size] light-edge bg-surface', log.isPlaceholderData && 'opacity-60')} aria-busy={log.isFetching}>
        {log.isError && !rows ? (
          <ErrorState error={log.error} what="the audit log" onRetry={() => void log.refetch()} />
        ) : !rows ? (
          <div className="h-full animate-pulse" />
        ) : rows.length === 0 ? (
          <EmptyState title="Nothing matches" action={params.size > 0 ? <Button onClick={() => setParams({}, { replace: true })}>Clear the filters</Button> : undefined}>
            Try a longer period.
          </EmptyState>
        ) : (
          <>
            <table ref={table} className="one-line stack w-full table-fixed text-sm [overflow-wrap:anywhere]" aria-label="Audit log">
              <thead className={STICKY_HEAD}>
                <tr>
                  {head('at', 'w-36 py-2 pl-5 pr-3')}
                  {head('who', cx(WIDE, 'w-[12%] px-3 py-2'))}
                  {head('action', 'w-[32%] px-3 py-2 [@container(min-width:56rem)]:w-[19%]')}
                  {head('object', 'px-3 py-2 [@container(min-width:56rem)]:w-[19%]')}
                  <th data-col="detail" aria-label="Detail" className={cx(WIDE, 'px-3 py-2 font-medium')}>
                    Detail
                    <ColumnEdge of="Detail" />
                  </th>
                  {head('from', cx(WIDE, 'w-40 py-2 pl-3 pr-5'))}
                </tr>
              </thead>
              <tbody>
                {rows.map((e) => {
                  const failed = OUTCOMES[e.outcome]
                  const detail = detailText(e)
                  const who = (
                    <>
                      {e.actor}
                      {e.actor_kind === 'api_token' && <span className="text-muted"> (token)</span>}
                      {e.actor_kind === 'assistant' && <span className="text-muted"> (AI)</span>}
                    </>
                  )
                  return (
                    <tr key={e.seq} className="border-b border-line/60 last:border-0 hover:bg-raised/50">
                      <td className="py-2 pl-5 pr-3">
                        <Time at={e.at} />
                        <div className={NARROW}>{who}</div>
                        {e.source_ip && <div className={cx(NARROW, 'font-mono text-xs text-muted')}>{e.source_ip}</div>}
                      </td>
                      <td className={cx(WIDE, 'px-3 py-2')}>{who}</td>
                      <td className="px-3 py-2 max-md:order-first max-md:font-medium">
                        <button type="button" onClick={() => setShown(e)} className="text-left text-brand hover:underline">
                          {actionText(e)}
                        </button>{' '}
                        {failed && <Chip kind="crit">{failed}</Chip>}
                      </td>
                      <td className="px-3 py-2">
                        {objectText(e)}
                        {detail && (
                          <div className={cx(NARROW, 'text-muted')}>
                            <span className="max-md:line-clamp-3 md:block md:truncate">{detail}</span>
                          </div>
                        )}
                      </td>
                      <td className={cx(WIDE, 'px-3 py-2 text-muted')}>
                        <span className="max-md:line-clamp-3 md:block md:truncate">{detail || '—'}</span>
                      </td>
                      <td className={cx(WIDE, 'py-2 pl-3 pr-5 font-mono text-xs')}>{e.source_ip ?? '—'}</td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
            <div className="flex items-center gap-3 px-5 py-3 text-xs text-muted">
              {log.hasNextPage ? (
                <Button size="sm" busy={log.isFetchingNextPage} onClick={() => void log.fetchNextPage()}>
                  Show older
                </Button>
              ) : (
                <span>That is all.</span>
              )}
              {log.isFetchNextPageError && <span className="text-crit">Older entries could not be loaded: {log.error?.message}</span>}
            </div>
          </>
        )}
      </div>
      <p className="text-xs text-muted">Kept forever. Nobody can edit or delete an entry in Sentinel.</p>
      {shown && <EntryDialog entry={shown} onClose={() => setShown(null)} />}
      {checking && <CheckDialog onClose={() => setChecking(false)} />}
    </div>
  )
}
