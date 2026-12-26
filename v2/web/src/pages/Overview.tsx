import type { ReactNode } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { SiteFilter } from '../list/Filters'
import { LIVE } from '../live/live'
import { ActiveProblems } from '../overview/ActiveProblems'
import { failing, total, troubled, verdict, type Figures } from '../overview/figures'
import { GettingStarted } from '../overview/GettingStarted'
import { PlannedDowntime } from '../overview/PlannedDowntime'
import { RecentlyFixed } from '../overview/RecentlyFixed'
import { AvailabilityCard, Noisiest } from '../overview/Tables'
import { Trend } from '../overview/Trend'
import { cx } from '../ui'

const TONE = { ok: 'text-ok', warn: 'text-warn', crit: 'text-crit', muted: 'text-muted' }
const EDGE = { ok: 'border-ok/40', warn: 'border-warn/50', crit: 'border-crit/50', muted: 'border-line' }

/** Is everything all right, and if not, what is wrong? */
export function Overview() {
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
          <div className="grid gap-5 lg:grid-cols-3">
            <div className="min-w-0 lg:col-span-2">
              <Trend steps={f.trend} hours={hours} onHours={(h) => set('hours', h === 24 ? '' : String(h))} />
            </div>
            <Noisiest rows={f.noisiest} />
          </div>
        </>
      )}
      <div className="grid gap-5 lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-5">
          {f && <AvailabilityCard of={f.availability} hosts={total(f.hosts)} />}
          <PlannedDowntime site={site} />
        </div>
        <RecentlyFixed site={site} />
      </div>
    </div>
  )
}

function Verdict({ f, site, onSite }: { f: Figures; site: string; onSite: (v: string) => void }) {
  const v = verdict(f)
  const { hosts: h, services: s, outside: o } = f
  const at = site && `&folder_id=${site}`
  return (
    <section aria-label="In short" className={cx('flex flex-wrap items-center gap-x-8 gap-y-4 rounded-xl border bg-surface px-5 py-4', EDGE[v.tone])}>
      <h1 className="flex min-w-0 flex-1 basis-56 items-center gap-3 text-2xl font-semibold">
        <span aria-hidden className={TONE[v.tone]}>
          {v.icon}
        </span>
        {v.text}
      </h1>
      <Total name="Hosts" n={total(h)}>
        {/* A website or domain name without a host check is up when its services are OK. */}
        <Part n={(h.up ?? 0) + (h.ok ?? 0)} word="up" tone="text-ok" to={`/hosts?state=up${h.ok ? ',none' : ''}${at}`} />
        <Part n={h.down} word="down" tone="text-crit" to={`/hosts?state=down${at}`} />
        <Part n={h.unreachable} word="unreachable" tone="text-unkn" to={`/hosts?state=unreachable${at}`} />
        <Part n={h.trouble} word="in trouble" tone="text-warn" to={`/hosts?state=none${at}`} />
        <Part n={h.downtime} word="in downtime" tone="text-muted" to="/downtimes" />
        <Part n={h.affected} word="affected" tone="text-muted" to={`/hosts?state=unreachable${at}`} />
        <Part n={h.pending} word="pending" tone="text-muted" to={`/hosts?state=pending,none${at}`} />
        <Part n={h.none} word="not checked" tone="text-muted" to={`/hosts?state=none${at}`} />
        <Part n={h.paused} word="paused" tone="text-muted" to={`/hosts?state=paused${at}`} />
        <Part n={h.disabled} word="disabled" tone="text-muted" to={`/hosts?state=disabled${at}`} />
      </Total>
      <Total name="Services" n={total(s)}>
        <Part n={s.ok} word="OK" tone="text-ok" to={`/services?state=ok${at}`} />
        <Part n={troubled(s)} word="not OK" tone="text-warn" to={`/services?state=critical,warning,unknown${at}`} />
        <Part n={s.downtime} word="in downtime" tone="text-muted" to="/downtimes" />
        <Part n={s.affected} word="affected" tone="text-muted" to={`/services?state=critical,warning,unknown${at}`} />
        <Part n={s.pending} word="pending" tone="text-muted" to={`/services?state=pending${at}`} />
        <Part n={s.paused} word="paused" tone="text-muted" to={`/services?state=paused${at}`} />
        <Part n={s.disabled} word="disabled" tone="text-muted" to={`/services?state=disabled${at}`} />
      </Total>
      {total(o) > 0 && (
        <Total name="Outside services" n={total(o)}>
          <Part n={(o.up ?? 0) + (o.ok ?? 0)} word="OK" tone="text-ok" to="/outside" />
          <Part n={failing(o)} word="in trouble" tone="text-warn" to="/outside" />
          <Part n={(o.downtime ?? 0) + (o.affected ?? 0)} word="in downtime" tone="text-muted" to="/downtimes" />
          <Part n={(o.pending ?? 0) + (o.none ?? 0)} word="not known yet" tone="text-muted" to="/outside" />
          <Part n={(o.paused ?? 0) + (o.disabled ?? 0)} word="off" tone="text-muted" to="/outside" />
        </Total>
      )}
      <SiteFilter value={site} onChange={onSite} />
    </section>
  )
}

function Total({ name, n, children }: { name: string; n: number; children: ReactNode }) {
  return (
    <div className="max-w-56 self-start">
      <p className="text-sm text-muted">{name}</p>
      <p className="text-2xl font-semibold tabular-nums">{n.toLocaleString('en-US')}</p>
      <p className="flex flex-wrap gap-x-3 text-sm">{children}</p>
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
