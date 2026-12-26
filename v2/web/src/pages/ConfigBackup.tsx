import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { CopyBadge } from '../configs/CopyBadge'
import { deltaText, useChanges, useCopies, useCopyNow, useRules, type Change, type DeviceCopy, type Rule } from '../configs/configs'
import { systemName } from '../configs/systems'
import { RuleDialog } from '../configs/RuleDialog'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, Pager, Table, Tabs, buttonClass, useToast, type Column } from '../ui'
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

const CHANGES: Column<Change>[] = [
  { key: 'at', header: 'Seen', phone: 'small', width: 'w-48', render: (c) => <Time at={c.at} /> },
  {
    key: 'host',
    header: 'Device',
    phone: 'title',
    render: (c) => (
      <Link to={`${configPath(c.host.id)}&version=${c.id}`} className={LINK}>
        {c.host.name}
      </Link>
    ),
  },
  { key: 'delta', header: 'Lines', phone: 'small', render: (c) => <span className="whitespace-nowrap tabular-nums">{deltaText(c)}</span> },
  { key: 'where', header: 'Where', phone: 'wide', width: 'w-1/2', render: (c) => <span className="font-mono text-[13px] [overflow-wrap:anywhere]">{c.sections.join(', ') || 'Top level'}</span> },
]

type Tab = 'devices' | 'changes' | 'rules'

/** Copies of the configurations of switches and firewalls. */
export function ConfigBackup() {
  const me = useMe()
  const toast = useToast()
  const [params, setParams] = useSearchParams()
  const [text, setText] = useState('')
  const [editing, setEditing] = useState<Rule | 'new' | null>(null)
  const tab = (['changes', 'rules'] as const).find((t) => t === params.get('tab')) ?? 'devices'
  const breaking = Number(params.get('rule'))
  const copies = useCopies()
  const rules = useRules()
  const now = useCopyNow()
  if (copies.isError && !copies.data) return <ErrorState error={copies.error} what="the devices" onRetry={() => void copies.refetch()} full />
  const all = copies.data ?? []
  const rows = all.filter((d) => (!breaking || d.broken.some((r) => r.id === breaking)) && `${d.host.name} ${d.folder} ${systemName(d.system)}`.toLowerCase().includes(text.trim().toLowerCase()))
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
              <Button size="sm" onClick={() => setParams({}, { replace: true })}>
                Breaks “{rule.name}” ✕
              </Button>
            )}
            {tab === 'devices' && <input type="search" aria-label="Find a device" placeholder="Name, site or system" value={text} onChange={(e) => setText(e.target.value)} className="h-9 w-56 max-md:w-full rounded-md border border-line bg-bg px-3 text-sm" />}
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
        onChange={(t) => setParams(t === 'devices' ? {} : { tab: t }, { replace: true })}
        fill
        items={[
          { key: 'devices', label: 'Devices', count: copies.data?.length },
          { key: 'changes', label: 'Changes' },
          { key: 'rules', label: 'Rules', count: rules.data?.length, bad: rules.data?.filter((r) => r.broken > 0).length },
        ]}
      >
        {tab === 'devices' && <Table label="Devices" columns={DEVICES} rows={rows} rowKey={(d) => String(d.host.id)} loading={copies.isPending} initialSort={{ key: 'state', dir: 'asc' }} empty="No device fits." />}
        {tab === 'changes' && <Changes />}
        {tab === 'rules' && <Rules rules={rules.data} loading={rules.isPending} onOpen={mayEdit ? setEditing : undefined} onBroken={(r) => setParams({ rule: String(r.id) })} />}
      </Tabs>
      {editing && <RuleDialog rule={editing === 'new' ? undefined : editing} onClose={() => setEditing(null)} />}
    </div>
  )
}

function Changes() {
  const [page, setPage] = useState(1)
  const list = useChanges((page - 1) * 50)
  if (list.isError && !list.data) return <ErrorState error={list.error} what="the changes" onRetry={() => void list.refetch()} />
  return (
    <div className="flex h-full flex-col">
      <div className="min-h-0 flex-1">
        <Table label="Changes" columns={CHANGES} rows={list.data?.items ?? []} rowKey={(c) => String(c.id)} loading={list.isPending} empty="Nothing has changed since the first copies." />
      </div>
      {list.data && <Pager label="Pages of changes" page={page} size={50} total={list.data.total} onPage={setPage} />}
    </div>
  )
}

const STATES = { none: 'Only shown here', warning: 'Warning', critical: 'Critical' }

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
  return <Table label="Rules" columns={columns} rows={rules ?? []} rowKey={(r) => String(r.id)} loading={loading} initialSort={{ key: 'broken', dir: 'asc' }} empty="No rules." />
}
