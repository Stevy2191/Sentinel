import type { ReactNode } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { SiteFilter } from '../list/Filters'
import { LIVE } from '../live/live'
import { ActiveProblems } from '../overview/ActiveProblems'
import { total, verdict, type Figures } from '../overview/figures'
import { GettingStarted } from '../overview/GettingStarted'
import { ServerHealth } from '../overview/ServerHealth'
import { AvailabilityCard, Noisiest } from '../overview/Tables'
import { Trend } from '../overview/Trend'
import { cx } from '../ui'

const TONE = { ok: 'text-ok', warn: 'text-warn', crit: 'text-crit', muted: 'text-muted' }
const EDGE = { ok: 'border-ok/40', warn: 'border-warn/50', crit: 'border-crit/50', muted: 'border-line' }

/** Is everything all right, and if not, what is wrong? */
export function Overview() {
  const manages = can(useMe(), 'settings.manage')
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
    <div className="grid gap-5">
      <GettingStarted />
      {f ? (
        <Verdict f={f} site={site} onSite={(v) => set('site', v)} />
      ) : figures.isError ? (
        <ErrorState error={figures.error} what="the overview" onRetry={() => void figures.refetch()} />
      ) : (
        <div className="h-28 animate-pulse rounded-xl bg-raised" />
      )}
      <ActiveProblems site={site} />
      {f && (
        <>
          <div className="grid items-start gap-5 lg:grid-cols-3">
            <div className="min-w-0 lg:col-span-2">
              <Trend steps={f.trend} hours={hours} onHours={(h) => set('hours', h === 24 ? '' : String(h))} />
            </div>
            <Noisiest rows={f.noisiest} />
          </div>
          <AvailabilityCard of={f.availability} />
        </>
      )}
      {manages && <ServerHealth />}
    </div>
  )
}

function Verdict({ f, site, onSite }: { f: Figures; site: string; onSite: (v: string) => void }) {
  const v = verdict(f)
  const { hosts: h, services: s } = f
  const at = site && `&folder_id=${site}`
  const bad = (s.critical ?? 0) + (s.warning ?? 0) + (s.unknown ?? 0)
  return (
    <section aria-label="In short" className={cx('flex flex-wrap items-center gap-x-10 gap-y-4 rounded-xl border bg-surface px-5 py-4', EDGE[v.tone])}>
      <h1 className="flex min-w-0 flex-1 basis-72 items-center gap-3 text-2xl font-semibold">
        <span aria-hidden className={TONE[v.tone]}>
          {v.icon}
        </span>
        {v.text}
      </h1>
      <Total name="Hosts" n={total(h)}>
        <Part n={h.up} word="up" tone="text-ok" to={`/hosts?state=up${at}`} />
        <Part n={h.down} word="down" tone="text-crit" to={`/hosts?state=down${at}`} />
        <Part n={h.unreachable} word="unreachable" tone="text-unkn" to={`/hosts?state=unreachable${at}`} />
      </Total>
      <Total name="Services" n={total(s)}>
        <Part n={s.ok} word="OK" tone="text-ok" to={`/services?state=ok${at}`} />
        <Part n={bad} word="not OK" tone="text-warn" to={`/services?state=critical,warning,unknown${at}`} />
      </Total>
      <SiteFilter value={site} onChange={onSite} />
    </section>
  )
}

function Total({ name, n, children }: { name: string; n: number; children: ReactNode }) {
  return (
    <div>
      <p className="text-sm text-muted">{name}</p>
      <p className="text-2xl font-semibold tabular-nums">{n.toLocaleString('en-US')}</p>
      <p className="flex gap-3 text-sm">{children}</p>
    </div>
  )
}

function Part({ n = 0, word, tone, to }: { n?: number; word: string; tone: string; to: string }) {
  if (n === 0) return null
  return (
    <Link to={to} className={cx('whitespace-nowrap tabular-nums hover:underline', tone)}>
      {n.toLocaleString('en-US')} {word}
    </Link>
  )
}
