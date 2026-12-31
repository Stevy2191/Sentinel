import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { CopyBadge } from '../configs/CopyBadge'
import { COPY_WORDS, deltaText, useChanges, useCopies, useCopyNow, useRules, type Change, type DeviceCopy, type Rule } from '../configs/configs'
import { systemName } from '../configs/systems'
import { RuleDialog } from '../configs/RuleDialog'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { withParam } from '../list/address'
import { FilterBar, SearchFilter } from '../list/Filters'
import { listQuery, useListState } from '../list/list-state'
import { DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { Time } from '../time/Time'
import { Button, Tabs, buttonClass, useToast, type Column } from '../ui'
import { Chip } from '../ui/Chip'

const LINK = 'font-medium text-brand hover:underline'
const configPath = (host: number) => `/hosts/${host}?tab=config`

const DEVICES: Column<DeviceCopy>[] = [
  {
    key: 'name',
    header: 'Device',
    sortValue: (d) => d.host.name.toLowerCase(),
    render: (d) => (
      <>
        <Link to={configPath(d.host.id)} className={LINK}>
          {d.host.name}
        </Link>
        <span className="block text-xs text-muted">{d.folder}</span>
      </>
    ),
  },
  { key: 'system', header: 'System', phone: 'small', sortValue: (d) => systemName(d.system), render: (d) => systemName(d.system) },
  {
    key: 'state',
    header: 'Backup',
    width: 'w-1/3',
    phone: 'wide',
    sortValue: (d) => ['key_changed', 'failing', 'running', 'waiting', 'first_by_hand', 'no_sign_in', 'ok', 'off'].indexOf(d.state),
    render: (d) => (
      <>
        <CopyBadge state={d.state} />
        {d.error && <span className="mt-0.5 block break-words text-xs text-muted">{d.error}</span>}
      </>
    ),
  },
  { key: 'copied', header: 'Last copy', phone: 'small', sortValue: (d) => d.copied_at ?? '', render: (d) => (d.copied_at ? <Time at={d.copied_at} style="relative" /> : <span className="text-muted">Never</span>) },
  { key: 'changed', header: 'Last change', phone: 'small', sortValue: (d) => d.changed_at ?? '', render: (d) => (d.changed_at ? <Time at={d.changed_at} style="relative" /> : '—') },
  {
    key: 'rules',
    header: 'Rules',
    phone: 'small',
    sortValue: (d) => -d.broken.length,
    render: (d) =>
      d.broken.length > 0 ? (
        <span title={d.broken.map((r) => r.name).join('\n')} className="whitespace-nowrap font-medium text-warn">
          <span aria-hidden>▲</span> {d.broken.length} broken
        </span>
      ) : d.rules > 0 && d.copied_at ? (
        <span className="whitespace-nowrap text-ok">
          <span aria-hidden>✓</span> {d.rules} met
        </span>
      ) : (
        '—'
      ),
  },
]

const FACETS: Facet<DeviceCopy>[] = [
  { key: 'state', label: 'Backup', of: (d) => ({ key: d.state, name: COPY_WORDS[d.state] }) },
  { key: 'system', label: 'System', none: 'Not known', of: (d) => (d.system ? { key: d.system, name: systemName(d.system) } : null) },
  { key: 'site', label: 'Folder', of: (d) => ({ key: d.folder, name: d.folder }) },
]
const SEARCH = (d: DeviceCopy) => [d.host.name, d.folder, systemName(d.system)]
const WORST = { key: 'state', dir: 'asc' } as const

const CHANGES: DataColumn<Change>[] = [
  { key: 'at', header: 'Seen', phone: 'small', fixed: true, sortable: true, className: 'w-48', render: (c) => <Time at={c.at} /> },
  {
    key: 'host',
    header: 'Device',
    phone: 'title',
    fixed: true,
    sortable: true,
    render: (c) => (
      <Link to={`${configPath(c.host.id)}&version=${c.id}`} className={LINK}>
        {c.host.name}
      </Link>
    ),
  },
  { key: 'delta', header: 'Lines', phone: 'small', sortable: true, render: (c) => <span className="whitespace-nowrap tabular-nums">{deltaText(c)}</span> },
  { key: 'where', header: 'Where', className: 'w-1/2', render: (c) => <span className="font-mono text-[13px] [overflow-wrap:anywhere]">{c.sections.join(', ') || 'Top level'}</span> },
]

type Tab = 'devices' | 'changes' | 'rules'

/** Copies of the configurations of switches and firewalls. */
export function ConfigBackup() {
  const me = useMe()
  const toast = useToast()
  const [params, setParams] = useSearchParams()
  const [editing, setEditing] = useState<Rule | 'new' | null>(null)
  const tab = (['changes', 'rules'] as const).find((t) => t === params.get('tab')) ?? 'devices'
  const breaking = Number(params.get('rule'))
  const copies = useCopies()
  const rules = useRules()
  const now = useCopyNow()
  if (copies.isError && !copies.data) return <ErrorState error={copies.error} what="the devices" onRetry={() => void copies.refetch()} full />
  const all = copies.data ?? []
  const rows = breaking ? all.filter((d) => d.broken.some((r) => r.id === breaking)) : all
  const good = all.filter((d) => d.state === 'ok').length
  const rule = rules.data?.find((r) => r.id === breaking)
  const mayEdit = can(me, 'settings.manage')
  if (copies.data?.length === 0)
    return (
      <div className="flex min-h-full flex-col gap-4 lg:h-full">
        <PageHeader title="Config backup" />
        <EmptyState
          title="No devices yet"
          action={
            can(me, 'credentials.manage') && (
              <Link to="/config/credentials?credential=new" className={buttonClass('primary')}>
                Add an SSH sign-in
              </Link>
            )
          }
        >
          Every night Sentinel copies the configuration of Cisco, FortiGate, EdgeSwitch and FortiSwitch devices, and shows what changed.
        </EmptyState>
      </div>
    )
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Config backup"
        detail={copies.data && `${good} of ${all.length} backed up`}
        actions={
          <>
            {tab === 'devices' && rule && (
              <Button size="sm" onClick={() => setParams(withParam('rule', null), { replace: true })}>
                Breaks “{rule.name}” ✕
              </Button>
            )}
            {tab === 'devices' && can(me, 'problems.act') && (
              <Button variant="primary" busy={now.isPending} onClick={() => now.mutate(undefined, { onSuccess: () => toast.push({ kind: 'success', title: 'Backing up now' }) })}>
                Back up all now
              </Button>
            )}
            {tab === 'rules' && mayEdit && (
              <Button variant="primary" onClick={() => setEditing('new')}>
                + Rule
              </Button>
            )}
          </>
        }
      />
      <Tabs<Tab>
        label="Config backup"
        value={tab}
        onChange={(t) => setParams(t === 'devices' ? {} : { tab: t }, { replace: true, flushSync: true })}
        fill
        items={[
          { key: 'devices', label: 'Devices', count: copies.data?.length },
          { key: 'changes', label: 'Changes' },
          { key: 'rules', label: 'Rules', count: rules.data?.length, bad: rules.data?.filter((r) => r.broken > 0).length },
        ]}
      >
        {tab === 'devices' && <SiftedTable label="Devices" columns={DEVICES} rows={rows} facets={FACETS} search={SEARCH} placeholder="Name, site or system" usual={WORST} rowKey={(d) => String(d.host.id)} loading={copies.isPending} empty="No device fits." />}
        {tab === 'changes' && <Changes />}
        {tab === 'rules' && <Rules rules={rules.data} loading={rules.isPending} onOpen={mayEdit ? setEditing : undefined} onBroken={(r) => setParams({ rule: String(r.id) })} />}
      </Tabs>
      {editing && <RuleDialog rule={editing === 'new' ? undefined : editing} onClose={() => setEditing(null)} />}
    </div>
  )
}

const CHANGE_FILTERS = ['tab', 'q'] as const
const CHANGE_SORTS = ['at', 'host', 'delta']

function Changes() {
  const { state, setFilters, setSort, sortBy, setPage } = useListState(CHANGE_FILTERS, CHANGE_SORTS)
  const { q } = state.filters
  const list = useChanges(listQuery({ ...state, filters: { q } }))
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <FilterBar label="Filter the changes" on={0} search={<SearchFilter value={q} onChange={(v) => setFilters({ q: v })} placeholder="Device or section" />}>
        <ListSort columns={CHANGES} sort={state.sort} onSort={sortBy} />
      </FilterBar>
      <div className="min-h-0 flex-1">
        <DataTable
          label="Changes"
          noun="changes"
          columns={CHANGES}
          hidden={[]}
          rows={list.data?.items}
          total={list.data?.total}
          rowKey={(c) => c.id}
          sort={state.sort}
          onSort={setSort}
          page={state.page}
          onPage={setPage}
          error={list.error}
          onRetry={() => void list.refetch()}
          stale={list.isPlaceholderData}
          empty={q ? <EmptyState title="Nothing matches" action={<Button onClick={() => setFilters({ q: '' })}>Clear the search</Button>} /> : <EmptyState title="Nothing has changed since the first copies" />}
        />
      </div>
    </div>
  )
}

const STATES = { none: 'Only shown here', warning: 'Warning', critical: 'Critical' }

const RULE_FACETS: Facet<Rule>[] = [
  { key: 'met', label: 'Devices', of: (r) => (!r.enabled ? { key: 'off', name: 'Off' } : r.broken > 0 ? { key: 'broken', name: 'Broken' } : { key: 'met', name: 'Met' }) },
  { key: 'state', label: 'Problem', of: (r) => ({ key: r.state, name: STATES[r.state] }) },
  { key: 'for', label: 'For', none: 'Every system', of: (r) => r.systems.map((s) => ({ key: s, name: systemName(s) })) },
]
const RULE_SEARCH = (r: Rule) => [r.name, ...r.lines]
const MOST_BROKEN = { key: 'broken', dir: 'asc' } as const

function Rules({ rules, loading, onOpen, onBroken }: { rules?: Rule[]; loading: boolean; onOpen?: (r: Rule) => void; onBroken: (r: Rule) => void }) {
  const columns: Column<Rule>[] = [
    {
      key: 'name',
      header: 'Rule',
      sortValue: (r) => r.name.toLowerCase(),
      render: (r) => (
        <>
          {onOpen ? (
            <button type="button" onClick={() => onOpen(r)} className={`${LINK} text-left`}>
              {r.name}
            </button>
          ) : (
            <span className="font-medium">{r.name}</span>
          )}
          {!r.enabled && <> <Chip kind="plain">Off</Chip></>}
        </>
      ),
    },
    {
      key: 'lines',
      header: 'Configuration',
    phone: 'wide',
      width: 'w-1/3',
      render: (r) => (
        <>
          <span className="text-muted">{r.must ? 'Must have' : 'Must not have'}</span>
          {r.lines.map((l) => (
            <code key={l} className="block font-mono text-[13px] [overflow-wrap:anywhere]">
              {l}
            </code>
          ))}
        </>
      ),
    },
    { key: 'for', header: 'For', phone: 'wide', render: (r) => [r.systems.map(systemName).join(', '), r.host_groups.length > 0 && `only ${r.host_groups.map((g) => g.name).join(', ')}`].filter(Boolean).join(' · ') },
    { key: 'state', header: 'Problem', phone: 'small', sortValue: (r) => r.state, render: (r) => STATES[r.state] },
    {
      key: 'broken',
      header: 'Devices',
    phone: 'small',
      sortValue: (r) => -r.broken,
      render: (r) =>
        !r.enabled ? (
          '—'
        ) : r.broken > 0 ? (
          <button type="button" onClick={() => onBroken(r)} className="whitespace-nowrap font-medium text-warn hover:underline">
            <span aria-hidden>▲</span> {r.broken} of {r.devices} {r.broken === 1 ? 'breaks' : 'break'} it
          </button>
        ) : (
          <span className="whitespace-nowrap text-ok">
            <span aria-hidden>✓</span> {r.devices === 0 ? 'No devices yet' : r.devices === 1 ? '1 of 1 meets it' : `All ${r.devices} meet it`}
          </span>
        ),
    },
  ]
  return <SiftedTable facets={RULE_FACETS} search={RULE_SEARCH} placeholder="Rule or line" usual={MOST_BROKEN} label="Rules" columns={columns} rows={rules ?? []} rowKey={(r) => String(r.id)} loading={loading} empty="No rules." />
}
