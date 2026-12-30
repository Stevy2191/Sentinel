import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { SiteFilter } from '../list/Filters'
import { LIVE } from '../live/live'
import { ActiveProblems } from '../overview/ActiveProblems'
import { FIRST, needs, type OverviewPage } from '../overview/custom/boxes'
import { useBoxes, usePages, type Draft } from '../overview/custom/data'
import { EditPage } from '../overview/custom/EditPage'
import { PageGrid } from '../overview/custom/PageGrid'
import { PageMenu } from '../overview/custom/PageMenu'
import { total, type Figures } from '../overview/figures'
import { GettingStarted } from '../overview/GettingStarted'
import { Headline, InShort } from '../overview/InShort'
import { PlannedDowntime } from '../overview/PlannedDowntime'
import { RecentlyFixed } from '../overview/RecentlyFixed'
import { AvailabilityCard, Noisiest } from '../overview/Tables'
import { Trend } from '../overview/Trend'
import { usePrefs } from '../prefs/prefs'
import { Button } from '../ui'

const NUMBER = /^\d+$/

/** Is everything all right, and if not, what is wrong? Sentinel's own page,
 * or one that people put together. */
export function Overview() {
  const [params, setParams] = useSearchParams()
  const { prefs, update } = usePrefs()
  const [edit, setEdit] = useState<{ id: number | null; start: Draft } | null>(null)
  const site = NUMBER.test(params.get('site') ?? '') ? (params.get('site') ?? '') : ''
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
  const pages = usePages()
  // A link to a page opens it once; what is picked here stays.
  const asked = params.get('page')
  const wanted = NUMBER.test(asked ?? '') ? Number(asked) : prefs.overviewPage
  const page = pages.data?.find((p) => p.id === wanted) ?? null
  const pick = (id: number | null) => {
    update({ overviewPage: id })
    set('page', '')
  }
  const path = `/overview?hours=${page || edit ? 24 : hours}${site && `&folder_id=${site}`}`
  const figures = useQuery({ queryKey: ['overview', path], queryFn: ({ signal }) => api<Figures>('GET', path, undefined, signal), placeholderData: keepPreviousData, meta: LIVE })
  const f = figures.data

  if (edit)
    return (
      <EditPage
        key={edit.id ?? 'new'}
        {...edit}
        site={site}
        figures={f}
        onCancel={() => setEdit(null)}
        onSaved={(p) => {
          setEdit(null)
          pick(p.id)
        }}
        onDeleted={() => {
          setEdit(null)
          pick(null)
        }}
      />
    )

  const names = (pages.data ?? []).filter((p) => p.mine).map((p) => p.name.toLowerCase())
  const free = (name: string) => {
    for (let n = 1; ; n++) if (!names.includes((n === 1 ? name : `${name} ${n}`).toLowerCase())) return n === 1 ? name : `${name} ${n}`
  }
  const menu = <PageMenu pages={pages.data ?? []} open={page} onPick={(p) => pick(p?.id ?? null)} onNew={() => setEdit({ id: null, start: { name: free('My overview'), shared: false, boxes: FIRST } })} />
  const missing = <ErrorState error={figures.error} what="the overview" onRetry={() => void figures.refetch()} />

  // Do not show one page and then the other.
  if (wanted !== null && pages.isPending) return <div data-full className="h-72 animate-pulse rounded-xl bg-raised" />
  if (page)
    return (
      <div data-full className="grid gap-4">
        {f ? (
          <Headline f={f} site={site}>
            <SiteFilter value={site} onChange={(v) => set('site', v)} />
            {menu}
            <Button className="hidden lg:inline-flex" onClick={() => setEdit(page.mine ? { id: page.id, start: page } : { id: null, start: { name: free(page.name), shared: false, boxes: page.boxes } })}>
              {page.mine ? 'Change page' : 'Make a copy'}
            </Button>
          </Headline>
        ) : figures.isError ? (
          missing
        ) : (
          <div className="h-10 animate-pulse rounded bg-raised" />
        )}
        <Boxes page={page} site={site} figures={f} />
      </div>
    )
  return (
    <div data-full className="grid gap-4">
      <GettingStarted />
      {asked && pages.isSuccess && <p className="text-sm text-muted">That page is not there any more, or it is not shared with you. This is the standard one.</p>}
      {f ? <InShort f={f} site={site} onSite={(v) => set('site', v)} menu={menu} /> : figures.isError ? missing : <div className="h-72 animate-pulse rounded-xl bg-raised" />}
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

function Boxes({ page, site, figures }: { page: OverviewPage; site: string; figures: Figures | undefined }) {
  const boxes = useBoxes(needs(page.boxes), site)
  if (boxes.isError && !boxes.data) return <ErrorState error={boxes.error} what="the boxes" onRetry={() => void boxes.refetch()} />
  if (page.boxes.length === 0) return <p className="text-muted">This page is empty.</p>
  return <PageGrid boxes={page.boxes} site={site} figures={figures} data={boxes.data} />
}
