import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { ActiveProblems } from '../overview/ActiveProblems'
import { total, type Figures } from '../overview/figures'
import { GettingStarted } from '../overview/GettingStarted'
import { InShort } from '../overview/InShort'
import { PlannedDowntime } from '../overview/PlannedDowntime'
import { RecentlyFixed } from '../overview/RecentlyFixed'
import { AvailabilityCard, Noisiest } from '../overview/Tables'
import { CustomDraft } from '../overview/CustomDraft'
import { Trend } from '../overview/Trend'

/** Is everything all right, and if not, what is wrong? */
export function Overview() {
  const [params] = useSearchParams()
  return params.has('custom') ? <CustomDraft /> : <Standard />
}

function Standard() {
  const [params, setParams] = useSearchParams()
  const site = /^\d+$/.test(params.get('site') ?? '') ? (params.get('site') ?? '') : ''
  const hours = Number(params.get('hours')) || 24
  const set = (name: string, value: string) =>
    setParams(
      (p) => {
        if (value) p.set(name, value)
        else p.delete(name)
        return p
      },
      { replace: true, flushSync: true },
    )
  const path = `/overview?hours=${hours}${site && `&folder_id=${site}`}`
  const figures = useQuery({ queryKey: ['overview', path], queryFn: ({ signal }) => api<Figures>('GET', path, undefined, signal), placeholderData: keepPreviousData, meta: LIVE })
  const f = figures.data
  return (
    <div data-full className="grid gap-4">
      <GettingStarted />
      {f ? (
        <InShort f={f} site={site} onSite={(v) => set('site', v)} />
      ) : figures.isError ? (
        <ErrorState error={figures.error} what="the overview" onRetry={() => void figures.refetch()} />
      ) : (
        <div className="h-72 animate-pulse rounded-xl bg-raised" />
      )}
      <ActiveProblems site={site} />
      {f && (
        <div className="grid gap-4 lg:grid-cols-3">
          <div className="min-w-0 lg:col-span-2">
            <Trend steps={f.trend} hours={hours} onHours={(h) => set('hours', h === 24 ? '' : String(h))} />
          </div>
          <Noisiest rows={f.noisiest} />
        </div>
      )}
      <div className="grid gap-4 lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-4">
          {f && <AvailabilityCard of={f.availability} hosts={total(f.hosts)} />}
          <PlannedDowntime site={site} />
        </div>
        <RecentlyFixed site={site} />
      </div>
    </div>
  )
}
