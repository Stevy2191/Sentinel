import { useMemo, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { focusedRow, useKeys } from '../app/keys'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { MOST, problemTargets } from '../downtime/downtime'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { EmptyState } from '../feedback/EmptyState'
import { useHiddenColumns } from '../list/columns'
import { ColumnPicker, DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { FilterBar, HostFilter, SearchFilter, SelectFilter, SiteFilter } from '../list/Filters'
import { useListState, writeList } from '../list/list-state'
import { SavedViews } from '../list/SavedViews'
import { TagFilter } from '../list/TagFilter'
import { LIVE } from '../live/live'
import { OutsideVerdict } from '../outside/OutsideVerdict'
import { ActionDialog } from '../problems/ActionDialog'
import { HostName } from '../problems/HostName'
import { causes, outsideTotal, PROBLEM_FILTERS, PROBLEM_SORTS, problemQuery, problemTitle, usualSort, type Problem, type ProblemAction, type ProblemPage } from '../problems/problems'
import { SeverityBadge } from '../status/SeverityBadge'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { Button, Checkbox, Popover, buttonClass, useNarrow } from '../ui'
import { Chip } from '../ui/Chip'

/** The most problems one action takes. */
const MAX_AT_ONCE = 500
const LEVELS = [
  { value: 'disaster,high,average,warning', label: 'warning and up' },
  { value: 'disaster,high,average', label: 'average and up' },
  { value: 'disaster,high', label: 'high and up' },
  { value: 'disaster', label: 'disaster' },
]
const STATES = [
  { value: 'recent', label: 'last 24 hours' },
  { value: 'closed', label: 'history' },
]
const MORE: Array<{ action: ProblemAction; label: string }> = [
  { action: 'comment', label: 'Comment…' },
  { action: 'severity', label: 'Change severity…' },
  { action: 'suppress', label: 'Suppress…' },
  { action: 'unsuppress', label: 'Stop suppressing…' },
  { action: 'unacknowledge', label: 'Take back acknowledgement…' },
  { action: 'close', label: 'Close…' },
]

const COLUMNS: DataColumn<Problem>[] = [
  { key: 'severity', header: 'Severity', sortable: true, fixed: true, phone: 'mark', render: (p) => <SeverityBadge severity={p.severity} /> },
  { key: 'opened', header: 'Started', sortable: true, phone: 'small', render: (p) => <Time at={p.opened_at} style="day" /> },
  {
    key: 'host',
    header: 'Host',
    phone: 'title',
    className: 'min-w-32',
    sortable: true,
    fixed: true,
    render: (p) => <HostName of={p} className="break-words font-medium" />,
  },
  { key: 'site', header: 'Site', phone: 'small', render: (p) => p.site?.name ?? '—' },
  { key: 'problem', header: 'Problem', opens: true, fixed: true, phone: 'line', className: 'w-full', render: (p) => <What problem={p} /> },
  { key: 'times_fired', header: 'Times fired', phone: 'small', blank: (p) => p.times_fired < 2, render: (p) => <span className="tabular-nums">{p.times_fired.toLocaleString('en-US')}</span> },
  { key: 'ack', header: 'Ack', phone: 'small', blank: (p) => !p.acknowledged, render: (p) => <Ack of={p} /> },
  { key: 'duration', header: 'Duration', sortable: true, phone: 'small', render: (p) => <Lasted from={p.opened_at} to={p.closed_at} /> },
  { key: 'ticket', header: 'Ticket', phone: 'small', blank: (p) => !p.ticket, render: (p) => <Ticket of={p} /> },
]

function What({ problem: p }: { problem: Problem }) {
  return (
    <>
      <Link to={`/problems/${p.id}`} className="font-medium text-brand hover:underline">
        {problemTitle(p)}
      </Link>
      {p.symptoms + p.hosts_cut_off > 0 && (
        <>
          {' '}
          <Chip kind="brand">{causes(p)}</Chip>
        </>
      )}
      {!p.closed_at && <OutsideVerdict host={p.host.id} />}
      {p.needs_fix && (
        <>
          {' '}
          <Chip kind="warn">Needs a fix note</Chip>
        </>
      )}
      {/* From the device: always plain text. */}
      <span className="line-clamp-2 break-words text-muted">{p.output}</span>
      {p.root && (
        <span className="block text-xs text-muted">
          Caused by{' '}
          <Link to={`/problems/${p.root.id}`} className="text-brand hover:underline">
            a problem on {p.root.host.name}
          </Link>
        </span>
      )}
      {p.downtime && (
        <span className="block text-xs text-muted">
          In downtime until <Time at={p.downtime.until} />
        </span>
      )}
      {p.suppressed_until && (
        <span className="block text-xs text-muted">
          Suppressed until <Time at={p.suppressed_until} />
        </span>
      )}
      {p.closed_at && (
        <span className="block text-xs text-muted">
          Ended <Time at={p.closed_at} />
          {p.close_note && `: ${p.close_note}`}
        </span>
      )}
    </>
  )
}

function Ack({ of: { acknowledged } }: { of: Problem }) {
  if (!acknowledged) return <span className="text-muted">—</span>
  return (
    <span title={`Acknowledged by ${acknowledged.by}`} className="inline-flex max-w-36 items-center gap-1 rounded-full bg-ok/15 px-2.5 py-0.5 text-xs font-semibold text-ok">
      <span aria-hidden>✓</span>
      <span className="truncate">{acknowledged.by}</span>
    </span>
  )
}

function Ticket({ of: { ticket } }: { of: Problem }) {
  if (!ticket) return '—'
  if (!ticket.url) return ticket.number
  return (
    <a href={ticket.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
      {ticket.number}
    </a>
  )
}

export function Problems() {
  const { state, setFilters, setSort, sortBy, setPage, setAll } = useListState(PROBLEM_FILTERS, PROBLEM_SORTS, usualSort)
  const { hidden, toggle } = useHiddenColumns('problems', ['site', 'ticket'])
  const narrow = useNarrow()
  const mayAct = can(useMe(), 'problems.act')
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set())
  const [action, setAction] = useState<ProblemAction | 'downtime' | null>(null)
  const query = problemQuery(state)
  const problems = useQuery({
    queryKey: ['problems', 'list', query],
    queryFn: ({ signal }) => api<ProblemPage>('GET', `/problems?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const f = state.filters
  const onPage = problems.data?.items.filter((p) => selected.has(p.id)) ?? []
  /** On the selected problems, or else the row the keyboard is on. */
  const act = (what: ProblemAction | 'downtime') => () => {
    const row = focusedRow()
    if (nothing && row === null) return
    if (nothing && row !== null) setSelected(new Set([row]))
    if (!tooMany && (what !== 'downtime' || nothing || canPlan)) setAction(what)
  }
  useKeys(mayAct ? { a: act('acknowledge'), c: act('comment'), d: act('downtime') } : {})
  const canPlan = onPage.length === selected.size && onPage.length <= MOST
  const current = useMemo(() => writeList(state).toString(), [state])
  const filtered = Object.values(f).some(Boolean)
  const others = problems.data ? outsideTotal(problems.data, f.severity) : 0
  const grouped = others > 0 && f.state !== 'closed'
  const nothing = selected.size === 0
  const tooMany = selected.size > MAX_AT_ONCE
  const buttons = mayAct && (
      <>
        {!nothing && !tooMany && (
          <Popover label="More" title="More to do with the selected problems">
            {(shut) => (
              <ul>
                {MORE.map((m) => (
                  <li key={m.action}>
                    <button
                      type="button"
                      className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised"
                      onClick={() => {
                        shut()
                        setAction(m.action)
                      }}
                    >
                      {m.label}
                    </button>
                  </li>
                ))}
                <li>
                  <button
                    type="button"
                    disabled={!canPlan}
                    title={canPlan ? undefined : `At most ${MOST} problems, all on this page`}
                    className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised disabled:opacity-50"
                    onClick={() => {
                      shut()
                      setAction('downtime')
                    }}
                  >
                    Plan downtime…
                  </button>
                </li>
              </ul>
            )}
          </Popover>
        )}
        <Button
          variant="primary"
          disabled={nothing || tooMany}
          title={nothing ? 'Tick the problems first' : tooMany ? `At most ${MAX_AT_ONCE} at a time` : undefined}
          onClick={() => setAction('acknowledge')}
        >
          {narrow ? 'Acknowledge' : 'Acknowledge selected'}
        </Button>
      </>
  )
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Problems"
        detail={problems.data?.total.toLocaleString('en-US')}
        actions={!narrow && buttons}
      />
      <FilterBar
        label="Filter the problems"
        on={[f.severity, f.state, f.folder_id, f.tag, f.acked, f.suppressed, f.symptoms, f.outside].filter(Boolean).length}
        search={<SearchFilter value={f.q} onChange={(q) => setFilters({ q })} placeholder="Host or problem" />}
        chosen={<HostFilter id={f.host_id} onClear={() => setFilters({ host_id: '' })} clear="Show the problems of all hosts" />}
        more={
          <>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 max-md:col-span-2 max-md:py-2 md:contents">
              <Checkbox label="Show acknowledged" className="px-1" checked={f.acked !== 'no'} onChange={(e) => setFilters({ acked: e.target.checked ? '' : 'no' })} />
              {f.state !== 'closed' && <Checkbox label="Show suppressed" className="px-1" checked={f.suppressed === 'yes'} onChange={(e) => setFilters({ suppressed: e.target.checked ? 'yes' : '' })} />}
              {f.state !== 'closed' && <Checkbox label="Show symptoms" className="px-1" checked={f.symptoms === 'yes'} onChange={(e) => setFilters({ symptoms: e.target.checked ? 'yes' : '' })} />}
              <Checkbox label="Show outside services" className="px-1" checked={f.outside !== 'no'} onChange={(e) => setFilters({ outside: e.target.checked ? '' : 'no' })} />
            </div>
            <div className="flex flex-wrap gap-2 max-md:contents sm:ml-auto">
              <ColumnPicker columns={COLUMNS} hidden={hidden} onToggle={toggle} />
              <SavedViews page="problems" current={current} onPick={setAll} />
            </div>
            <ListSort columns={COLUMNS} sort={state.sort} onSort={sortBy} />
          </>
        }
      >
        <SelectFilter label="Severity" value={f.severity} onChange={(v) => setFilters({ severity: v })} options={LEVELS} />
        <SelectFilter label="Show" none="open" value={f.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        <SiteFilter value={f.folder_id} onChange={(v) => setFilters({ folder_id: v })} />
        <TagFilter value={f.tag} onChange={(v) => setFilters({ tag: v })} />
      </FilterBar>
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Problems"
          noun="problems"
          columns={COLUMNS}
          hidden={hidden}
          rows={problems.data?.items}
          total={problems.data?.total}
          rowKey={(p) => p.id}
          sort={state.sort ?? usualSort(f)}
          onSort={setSort}
          page={state.page}
          onPage={setPage}
          error={problems.error}
          onRetry={() => void problems.refetch()}
          stale={problems.isPlaceholderData}
          groupOf={grouped ? (p) => (p.outside ? { key: 'outside', name: 'Outside services', total: others } : { key: 'own', name: 'On our side', total: (problems.data?.total ?? 0) - others }) : undefined}
          selection={
            mayAct
              ? {
                  selected,
                  onChange: setSelected,
                  nameOf: (id) => {
                    const p = problems.data?.items.find((x) => x.id === id)
                    return p ? `${problemTitle(p)} on ${p.host.name}` : ''
                  },
                }
              : undefined
          }
          actions={
            <>
              {!nothing && (
                <>
                  <span className="tabular-nums">{selected.size.toLocaleString('en-US')} selected</span>
                  <Button size="sm" variant="ghost" onClick={() => setSelected(new Set())}>
                    Clear
                  </Button>
                  {/* In reach while ticking further down. */}
                  {narrow && buttons}
                </>
              )}
              {(!narrow || nothing) && (
                <a href={`/api/v2/problems.csv?${query}`} download className={buttonClass('secondary', 'sm')}>
                  Export CSV
                </a>
              )}
            </>
          }
          empty={
            problems.data && problems.data.total > 0 ? (
              <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
            ) : filtered ? (
              <EmptyState title="No problem matches" action={<Button onClick={() => setAll('')}>Show all open problems</Button>} />
            ) : (
              <EmptyState title="No open problems" joke="Inbox zero. Go touch grass." />
            )
          }
        />
      </div>
      {action === 'downtime' && <DowntimeForm targets={problemTargets(onPage)} onClose={() => setAction(null)} />}
      {action && action !== 'downtime' && <ActionDialog action={action} ids={[...selected]} onClose={() => setAction(null)} onDone={() => setSelected(new Set())} />}
    </div>
  )
}
