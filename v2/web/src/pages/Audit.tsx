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
import { SearchFilter, SelectFilter } from '../list/Filters'
import { Time } from '../time/Time'
import { Button, buttonClass, cx } from '../ui'
import { Chip } from '../ui/Chip'

const PAGE = 100
const WEEK = '168'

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
        { replace: true },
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
  const filter = query.toString()

  const log = useInfiniteQuery({
    queryKey: ['audit', 'list', filter],
    queryFn: ({ pageParam, signal }) => api<AuditEntry[]>('GET', `/audit?limit=${PAGE}${filter && `&${filter}`}${pageParam ? `&before=${pageParam}` : ''}`, undefined, signal),
    initialPageParam: 0,
    getNextPageParam: (last) => (last.length === PAGE ? last.at(-1)?.seq : undefined),
    placeholderData: keepPreviousData,
  })
  const rows = log.data?.pages.flat()

  return (
    <div className="flex h-full flex-col gap-4">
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
      <div className="flex flex-wrap items-center gap-2" role="search" aria-label="Filter the audit log">
        <SearchFilter value={params.get('q') ?? ''} onChange={search} placeholder="Who, what, object, IP" />
        <SelectFilter label="About" none="everything" value={params.get('kind') ?? ''} onChange={(v) => set('kind', v)} options={KINDS} />
        <SelectFilter label="Result" value={params.get('result') ?? ''} onChange={(v) => set('result', v)} options={[{ value: 'refused', label: 'failed or refused' }]} />
        <SelectFilter label="When" none="last 7 days" value={period} onChange={(v) => set('period', v)} options={PERIODS} />
      </div>
      <div className={cx('min-h-72 flex-1 overflow-auto rounded-xl border border-line bg-surface', log.isPlaceholderData && 'opacity-60')} aria-busy={log.isFetching}>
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
            <table className="w-full text-sm" aria-label="Audit log">
              <thead className="sticky top-0 bg-surface text-left text-xs text-muted">
                <tr className="border-b border-line">
                  <th className="py-2 pl-5 pr-3 font-medium">When</th>
                  <th className="px-3 py-2 font-medium">Who</th>
                  <th className="px-3 py-2 font-medium">Action</th>
                  <th className="px-3 py-2 font-medium">Object</th>
                  <th className="px-3 py-2 font-medium">Detail</th>
                  <th className="py-2 pl-3 pr-5 font-medium">From</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((e) => {
                  const failed = OUTCOMES[e.outcome]
                  return (
                    <tr key={e.seq} className="border-b border-line/60 last:border-0 hover:bg-raised/50">
                      <td className="whitespace-nowrap py-2 pl-5 pr-3">
                        <Time at={e.at} />
                      </td>
                      <td className="px-3 py-2">
                        {e.actor}
                        {e.actor_kind === 'api_token' && <span className="text-muted"> (token)</span>}
                      </td>
                      <td className="px-3 py-2">
                        <button type="button" onClick={() => setShown(e)} className="text-left text-brand hover:underline">
                          {actionText(e)}
                        </button>{' '}
                        {failed && <Chip kind="crit">{failed}</Chip>}
                      </td>
                      <td className="max-w-64 break-words px-3 py-2">{objectText(e)}</td>
                      <td className="min-w-48 px-3 py-2 text-muted">
                        <span className="line-clamp-2 break-words">{detailText(e) || '—'}</span>
                      </td>
                      <td className="whitespace-nowrap py-2 pl-3 pr-5 font-mono text-xs">{e.source_ip ?? '—'}</td>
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
