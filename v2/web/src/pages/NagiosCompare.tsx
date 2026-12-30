import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { span } from '../host/triggers'
import { FileChooser } from '../nagios/FileChooser'
import { narrowRows, sideOf, slimLog, type CompareRow, type Comparison, type FoundBy, type Narrow, type Side } from '../nagios/log'
import type { ImportFile } from '../nagios/plan'
import { Time } from '../time/Time'
import { Card, Pager, ScrollBox, Select, cx } from '../ui'
import { Chip } from '../ui/Chip'

const SIZE = 50
const DAY = 86_400
const FOUND: Record<FoundBy, string> = { nagios: 'Only Nagios', sentinel: 'Only Sentinel', both: 'Both' }

/** Every outage one of the two found and the other did not. */
export function NagiosCompare() {
  const [files, setFiles] = useState<{ id: number; list: ImportFile[] } | null>(null)
  const [days, setDays] = useState('')
  // The time of choosing, so that asking again is the same question.
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000))
  const since = days ? now - Number(days) * DAY : null
  const answer = useQuery({
    queryKey: ['nagios', 'compare', files?.id, since],
    queryFn: ({ signal }) => api<Comparison>('POST', '/nagios/compare', { files: files?.list, since }, signal),
    enabled: files !== null,
    placeholderData: keepPreviousData,
    gcTime: 0,
    staleTime: Infinity,
    refetchOnWindowFocus: false,
    retry: false,
  })
  const c = files ? answer.data : undefined
  return (
    <div className="space-y-4">
      <PageHeader title="Nagios side by side" />
      <FileChooser
        title="Nagios log"
        hint={
          <>
            <code>nagios.log</code>, and the days before it from <code>archives</code>.{' '}
            <Link to="/help/moving-from-nagios#side-by-side" className="text-brand hover:underline">
              Where to find them
            </Link>
          </>
        }
        tooLarge="These logs are too large together. Choose fewer days."
        files={files?.list}
        slim={slimLog}
        onFiles={(list) => {
          setNow(Math.floor(Date.now() / 1000))
          setFiles({ id: (files?.id ?? 0) + 1, list })
        }}
      />
      {files && answer.isPending && <Loading />}
      {files && <FormError error={answer.error} />}
      {c && (
        <div className={cx('space-y-4', answer.isPlaceholderData && 'opacity-70')} aria-busy={answer.isFetching}>
          {c.not_logs.length > 0 && (
            <p role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">
              Not a Nagios log: {c.not_logs.join(', ')}
            </p>
          )}
          <Totals answer={c} />
          <Outages answer={c} now={now} days={days} onDays={setDays} />
          {c.missing.length > 0 && <Missing answer={c} />}
        </div>
      )}
    </div>
  )
}

function Totals({ answer: c }: { answer: Comparison }) {
  const parts = [
    ['Only Nagios', c.only_nagios],
    ['Only Sentinel', c.only_sentinel],
    ['Both', c.both],
    ['Checks compared', c.compared],
  ] as const
  return (
    <Card title="Outages found by">
      <dl className="flex flex-wrap gap-x-10 gap-y-2">
        {parts.map(([what, n]) => (
          <div key={what} className="flex flex-col-reverse">
            <dt className="text-xs text-muted">{what}</dt>
            <dd className="text-2xl font-semibold tabular-nums">{n.toLocaleString('en-US')}</dd>
          </div>
        ))}
      </dl>
      {c.covered.length > 0 ? (
        <p className="mt-3 text-sm text-muted">
          {c.covered.slice(-4).map((s, i) => (
            <span key={s.from}>
              {i > 0 && ', then '}
              <Time at={s.from} /> to <Time at={s.to} />
            </span>
          ))}
          {c.covered.length > 4 && ` and ${c.covered.length - 4} earlier times`}
        </p>
      ) : (
        <p className="mt-3 text-sm text-muted">The log says nothing about this time.</p>
      )}
    </Card>
  )
}

function Outages({ answer, now, days, onDays }: { answer: Comparison; now: number; days: string; onDays: (days: string) => void }) {
  const [narrow, setNarrow] = useState<Narrow>({ found: 'one', least: 0 })
  const [page, setPage] = useState(1)
  // What lasts, lasts until the log ends.
  const end = answer.covered.at(-1)?.to ?? now
  const rows = narrowRows(answer.rows, narrow, end)
  const at = Math.min(page, Math.max(1, Math.ceil(rows.length / SIZE)))
  return (
    <Card title="Outages">
      <div className="mb-3 grid gap-3 sm:grid-cols-3 lg:max-w-2xl">
        <Select
          label="Found by"
          value={narrow.found}
          onChange={(e) => setNarrow({ ...narrow, found: e.target.value as Narrow['found'] })}
          options={[
            { value: 'one', label: 'Only one of them' },
            { value: 'nagios', label: 'Only Nagios' },
            { value: 'sentinel', label: 'Only Sentinel' },
            { value: 'both', label: 'Both' },
            { value: 'all', label: 'All' },
          ]}
        />
        <Select
          label="Lasted"
          value={String(narrow.least)}
          onChange={(e) => setNarrow({ ...narrow, least: Number(e.target.value) })}
          options={[
            { value: '0', label: 'Any time' },
            { value: '300', label: '5 minutes or more' },
            { value: '900', label: '15 minutes or more' },
            { value: '3600', label: 'An hour or more' },
          ]}
        />
        <Select
          label="When"
          value={days}
          onChange={(e) => onDays(e.target.value)}
          options={[
            { value: '', label: 'All of the log' },
            { value: '1', label: 'Last 24 hours' },
            { value: '7', label: 'Last 7 days' },
            { value: '30', label: 'Last 30 days' },
          ]}
        />
      </div>
      {rows.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted">{narrow.found === 'one' && narrow.least === 0 && answer.compared > 0 ? 'They agree on everything.' : 'None.'}</p>
      ) : (
        <div className="md:max-h-[36rem] overflow-auto rounded-lg border border-line" role="group" aria-label="List of outages" tabIndex={0}>
          <table className="w-full text-sm" aria-label="Outages">
            <thead className="sticky top-0 z-10 bg-surface text-left text-xs text-muted">
              <tr>
                {['Found by', 'What', 'Since', 'Lasted', 'What the check said'].map((h) => (
                  <th key={h} className="px-3 py-2 font-medium">
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.slice((at - 1) * SIZE, at * SIZE).map((r, i) => (
                <OutageRow key={`${r.host_id} ${r.service_id} ${r.problem_id} ${sideOf(r)?.from} ${i}`} row={r} end={end} />
              ))}
            </tbody>
          </table>
        </div>
      )}
      <Pager label="Pages of outages" page={at} size={SIZE} total={rows.length} onPage={setPage} />
    </Card>
  )
}

function OutageRow({ row: r, end }: { row: CompareRow; end: number }) {
  const side = sideOf(r)
  if (!side) return null
  const LINK = 'text-brand hover:underline'
  return (
    <tr className="border-t border-line/60 align-top">
      <td className="px-3 py-2">
        <Chip kind={r.found_by === 'both' ? 'ok' : 'warn'}>{FOUND[r.found_by]}</Chip>
      </td>
      <td className="break-words px-3 py-2">
        <Link to={`/hosts/${r.host_id}`} className={LINK}>
          {r.host}
        </Link>
        {r.service_id !== null && (
          <>
            {' / '}
            <Link to={`/services/${r.service_id}`} className={LINK}>
              {r.service}
            </Link>
          </>
        )}
      </td>
      <td className="whitespace-nowrap px-3 py-2">
        <Time at={side.from} />
      </td>
      <td className="whitespace-nowrap px-3 py-2 tabular-nums">{side.to === null ? `${span(Math.max(0, end - side.from))}, not over` : span(side.to - side.from)}</td>
      <td className="break-words px-3 py-2">
        <span className="capitalize">{side.state.toLowerCase()}</span>
        {side.downtime && ', in downtime'}
        {side.output && <span className="text-muted">: {side.output}</span>}
        {r.problem_id !== null && (
          <>
            {' '}
            <Link to={`/problems/${r.problem_id}`} className={LINK}>
              Problem
            </Link>
          </>
        )}
        {r.nagios && r.sentinel && <p className="text-xs text-muted">{first(r.nagios, r.sentinel)}</p>}
      </td>
    </tr>
  )
}

/** Who was first, and by how much. */
function first(nagios: Side, sentinel: Side): string {
  const by = nagios.from - sentinel.from
  if (Math.abs(by) < 60) return 'At the same time'
  return `${by > 0 ? 'Sentinel' : 'Nagios'} was ${span(Math.abs(by))} earlier`
}

function Missing({ answer }: { answer: Comparison }) {
  return (
    <Card title="Only in Nagios" detail={`${answer.missing.length.toLocaleString('en-US')} that Sentinel does not check`}>
      <ScrollBox label="Hosts and services only in Nagios">
        <table className="w-full text-sm" aria-label="Only in Nagios">
          <tbody>
            {answer.missing.slice(0, 1000).map((m) => (
              <tr key={`${m.host}\n${m.service}`} className="border-b border-line/60 last:border-0">
                <td className="break-words py-1.5 pr-3">{m.service ? `${m.host} / ${m.service}` : m.host}</td>
                <td className="py-1.5 text-right tabular-nums text-muted">{m.outages === 1 ? '1 outage' : `${m.outages} outages`}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </ScrollBox>
    </Card>
  )
}
