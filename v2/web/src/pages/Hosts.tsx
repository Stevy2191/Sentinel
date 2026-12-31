import { useMemo, useState } from 'react'
import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { HostsTabs } from '../agents/HostsTabs'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { useFoundParents } from '../host/found-parents'
import { useHostKinds } from '../host/host-kinds-list'
import { useRetired } from '../host/retired'
import { BulkEditDialog } from '../inventory/BulkEditDialog'
import { useHiddenColumns } from '../list/columns'
import { Chips } from '../list/Chips'
import { ColumnBoxes, DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { AWAY } from '../host/whereabouts'
import { FilterBar, SearchFilter, SelectFilter, SiteFilter } from '../list/Filters'
import { HostFilterPanel } from '../list/HostTools'
import { listQuery, useListState, writeList } from '../list/list-state'
import { ViewList } from '../list/SavedViews'
import { TagFilter } from '../list/TagFilter'
import { LIVE } from '../live/live'
import { HoverGraph } from '../status/HoverGraph'
import { ServiceCounts } from '../status/ServiceCounts'
import { PlannedMark } from '../downtime/PlannedMark'
import { StateBadge } from '../status/StateBadge'
import { UptimeBars } from '../status/UptimeBars'
import type { HostStatus, PageOf } from '../status/types'
import { sourceOf } from '../tags/host-tags'
import { Time } from '../time/Time'
import { Button, Popover, buttonClass, useNarrow, useToast } from '../ui'
import { Chip } from '../ui/Chip'

/** The most hosts one bulk edit takes. */
const MAX_BULK = 1_000
const FILTERS = ['q', 'state', 'kind', 'folder_id', 'tag', 'away', 'group'] as const
const SORTS = ['state', 'name', 'kind', 'address', 'site', 'since']
const GROUPS = [
  { value: 'kind', label: 'kind' },
  { value: 'site', label: 'site' },
]
/** Hidden until someone wants them: they made every row two lines high. */
const HIDDEN = ['site', 'last_check', 'output', 'tags', 'labels']
const STATES = [
  { value: 'down,unreachable', label: 'not up' },
  { value: 'down', label: 'down' },
  { value: 'unreachable', label: 'unreachable' },
  { value: 'up', label: 'up' },
  { value: 'pending', label: 'pending' },
  { value: 'none', label: 'no host check' },
  { value: 'paused', label: 'paused' },
  { value: 'disabled', label: 'disabled' },
]

const COLUMNS: DataColumn<HostStatus>[] = [
  {
    key: 'state',
    header: 'State',
    sortable: true,
    fixed: true,
    phone: 'mark',
    className: 'w-px whitespace-nowrap',
    render: (h) => (
      <span className="flex items-center gap-1.5">
        <StateBadge of="host" state={h.state} soft={h.soft} services={h.services} />
        {h.in_downtime && <PlannedMark host={h.id} />}
      </span>
    ),
  },
  {
    key: 'name',
    header: 'Host',
    sortable: true,
    fixed: true,
    phone: 'title',
    className: 'md:whitespace-nowrap',
    render: (h) => (
      <>
        <HoverGraph of={{ host: h.id }}>
          <Link to={`/hosts/${h.id}`} className="font-medium text-brand hover:underline">
            {h.name}
          </Link>
        </HoverGraph>
        {h.runs_at && (
          <span className="ml-2">
            <Chip kind="warn">Running at {h.runs_at.name}</Chip>
          </span>
        )}
        {h.is_sentinel && (
          <span className="ml-2 text-xs text-muted" title="Sentinel watches its own health here">
            This Sentinel server
          </span>
        )}
      </>
    ),
  },
  { key: 'kind', header: 'Kind', sortable: true, phone: 'small', className: 'whitespace-nowrap', render: (h) => h.kind },
  { key: 'address', header: 'Address', sortable: true, phone: 'line', render: (h) => <Address host={h} /> },
  { key: 'site', header: 'Site', sortable: true, phone: 'small', render: (h) => h.site?.name ?? '—' },
  { key: 'services', header: 'Services', phone: 'line', className: 'whitespace-nowrap', render: (h) => <ServiceCounts of={h.services} /> },
  {
    key: 'day',
    header: 'Last 24 h',
    phone: 'line',
    blank: (h) => !h.day,
    className: 'w-72',
    render: (h) => (
      <>
        <span className="mb-1 block text-xs text-muted md:hidden">Last 24 h</span>
        {h.day ? <UptimeBars name={h.name} day={h.day} /> : '—'}
      </>
    ),
  },
  { key: 'since', header: 'Since', sortable: true, phone: 'small', className: 'whitespace-nowrap', render: (h) => (h.since ? <Time at={h.since} style="relative" /> : '—') },
  { key: 'last_check', header: 'Checked', phone: 'small', render: (h) => <span className="text-muted">{h.last_check ? <Time at={h.last_check} style="relative" /> : '—'}</span> },
  { key: 'output', header: 'Output', phone: 'line', blank: (h) => !h.output, className: 'min-w-64', render: (h) => <span className="line-clamp-2 break-words">{h.output || '—'}</span> },
  {
    key: 'tags',
    header: 'Tags',
    phone: 'line',
    blank: (h) => h.tags.length === 0,
    render: (h) => <Chips items={h.tags.map((t) => ({ key: String(t.group_id), text: `${t.group}: ${t.choice}`, from: sourceOf(t), own: t.source?.kind === 'host' }))} what="tags" of={h.name} />,
  },
  {
    key: 'labels',
    header: 'Labels',
    phone: 'line',
    blank: (h) => h.labels.length === 0,
    render: (h) => <Chips items={h.labels.map((l) => ({ key: l, text: l, own: true }))} what="labels" of={h.name} />,
  },
]

/** The address, linked to the device's own web page if it has one. */
function Address({ host }: { host: HostStatus }) {
  const text = host.address ?? host.dns_name
  if (!text) return '—'
  if (!host.web_link) return <span className="font-mono text-xs">{text}</span>
  return (
    <a href={host.web_link} target="_blank" rel="noopener noreferrer" title={`Open ${host.web_link} in a new tab`} className="font-mono text-xs hover:text-brand hover:underline">
      {text}
      <span className="sr-only"> (opens the device’s web page in a new tab)</span>
    </a>
  )
}

export function Hosts() {
  const { state, setFilters, setSort, sortBy, setPage, setAll } = useListState(FILTERS, SORTS)
  const { hidden, toggle } = useHiddenColumns('hosts-2', HIDDEN)
  const toast = useToast()
  const narrow = useNarrow()
  const mayEdit = can(useMe(), 'inventory.edit')
  const retired = useRetired(mayEdit).data
  const unsure = useFoundParents(mayEdit).data?.items.length ?? 0
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set())
  const [editing, setEditing] = useState(false)
  const kinds = useHostKinds().data ?? []
  // Older addresses and saved views can say "none", which is now the usual.
  const group = GROUPS.find((g) => g.value === state.filters.group)?.value ?? ''
  // Outside services have a page of their own.
  const query = `${listQuery({ ...state, filters: { ...state.filters, group } })}&outside=false`
  const list = hidden.includes('day') ? query : `${query}&day=true`
  const hosts = useQuery({
    queryKey: ['status', 'hosts', list],
    queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?${list}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const current = useMemo(() => writeList(state).toString(), [state])
  const filtered = Object.entries(state.filters).some(([k, v]) => k !== 'group' && v)
  const total = hosts.data?.total ?? 0
  const picked = selected.size
  const everything = useMutation({
    mutationFn: async () => {
      const ids: number[] = []
      for (let offset = 0; offset < Math.min(total, MAX_BULK); offset += 500) {
        const params = writeList(state)
        params.delete('group')
        const page = await api<PageOf<HostStatus>>('GET', `/status/hosts?${params}&outside=false&limit=500&offset=${offset}`)
        ids.push(...page.items.map((h) => h.id))
      }
      return ids
    },
    onSuccess: (ids) => setSelected(new Set(ids)),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not select all hosts', detail: e.message }),
  })
  const acting = (
    <>
      <span className="text-sm tabular-nums text-muted">{picked.toLocaleString('en-US')} selected</span>
      {picked < total && total <= MAX_BULK && (
        <Button size={narrow ? 'sm' : 'md'} variant="ghost" busy={everything.isPending} onClick={() => everything.mutate()}>
          Select all {total.toLocaleString('en-US')}
        </Button>
      )}
      <Button size={narrow ? 'sm' : 'md'} variant="ghost" onClick={() => setSelected(new Set())}>
        Clear
      </Button>
      <Button size={narrow ? 'sm' : 'md'} variant={narrow ? 'secondary' : 'primary'} disabled={picked > MAX_BULK} onClick={() => setEditing(true)}>
        Bulk edit
      </Button>
    </>
  )
  const search = <SearchFilter value={state.filters.q} onChange={(q) => setFilters({ q })} placeholder="Name, address or label" />
  const groupBy = <SelectFilter label="Group by" none="nothing" value={group} onChange={(v) => setFilters({ group: v })} options={GROUPS} />
  const view = (
    <Popover label="View" title="What the list shows">
      {(close) => (
        <div className="space-y-4">
          <section>
            <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted">Columns</h2>
            <ColumnBoxes columns={COLUMNS} hidden={hidden} onToggle={toggle} wide />
          </section>
          <section>
            <h2 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted">Saved views</h2>
            <ViewList page="hosts" current={current} onPick={setAll} close={close} />
          </section>
          <a href={`/api/v2/status/hosts.csv?${query}`} download className={buttonClass('secondary', 'sm')}>
            Export CSV
          </a>
        </div>
      )}
    </Popover>
  )
  const add = mayEdit && (
    <Link to="/config/hosts/new" className={buttonClass('primary')}>
      Add host
    </Link>
  )
  return (
    <div data-full className="flex flex-col gap-3 md:h-full">
      <HostsTabs at="hosts" matching={filtered ? hosts.data?.total : undefined}>
        {narrow ? (
          <div className="ml-auto">{add}</div>
        ) : (
          <div className="ml-auto flex flex-wrap items-center justify-end gap-2">
            {picked > 0 ? (
              acting
            ) : (
              <>
                <div role="search" aria-label="Filter the hosts" className="flex items-center gap-2">
                  {search}
                  <HostFilterPanel value={state.filters} states={STATES} onChange={setFilters} />
                </div>
                {groupBy}
                {view}
                {add}
              </>
            )}
          </div>
        )}
      </HostsTabs>
      {narrow && (
        <FilterBar label="Filter the hosts" on={[state.filters.state, state.filters.kind, state.filters.folder_id, state.filters.tag, state.filters.away].filter(Boolean).length} search={search}>
          <SelectFilter label="State" value={state.filters.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
          <SelectFilter label="Kind" value={state.filters.kind} onChange={(v) => setFilters({ kind: v })} options={kinds.map((k) => ({ value: k.name, label: k.name }))} />
          <SiteFilter value={state.filters.folder_id} onChange={(v) => setFilters({ folder_id: v })} />
          <SelectFilter label="Running at" none="any site" value={state.filters.away} onChange={(v) => setFilters({ away: v })} options={AWAY} />
          <TagFilter value={state.filters.tag} onChange={(v) => setFilters({ tag: v })} />
          {groupBy}
          {view}
          <ListSort columns={COLUMNS} sort={state.sort} onSort={sortBy} />
        </FilterBar>
      )}
      {retired && retired.items.length > 0 && (
        <p className="text-sm">
          {retired.items.length === 1 ? '1 host has' : `${retired.items.length.toLocaleString('en-US')} hosts have`} been down for {retired.days} days or longer.{' '}
          <Link to="/hosts/retired" className="text-brand hover:underline">
            Still in use?
          </Link>
        </p>
      )}
      {unsure > 0 && (
        <p className="text-sm">
          Sentinel found what {unsure === 1 ? '1 host is' : `${unsure.toLocaleString('en-US')} hosts are`} reached through, and is not certain.{' '}
          <Link to="/hosts/reached-through" className="text-brand hover:underline">
            Check
          </Link>
        </p>
      )}
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Hosts"
          noun="hosts"
          columns={COLUMNS}
          // The headings say it already.
          hidden={group === 'site' ? [...hidden, 'site'] : hidden}
          rows={hosts.data?.items}
          total={hosts.data?.total}
          rowKey={(h) => h.id}
          sort={state.sort}
          onSort={setSort}
          page={state.page}
          onPage={setPage}
          error={hosts.error}
          onRetry={() => void hosts.refetch()}
          stale={hosts.isPlaceholderData}
          groupOf={
            group === 'site' ? (h) => ({ key: h.site?.id ?? 0, name: h.site?.name ?? 'No site', total: h.group_total })
            : group === 'kind' ? (h) => ({ key: h.kind, name: h.kind, total: h.group_total })
            : undefined
          }
          compact
          selection={mayEdit ? { selected, onChange: setSelected, nameOf: (id) => hosts.data?.items.find((h) => h.id === id)?.name ?? '' } : undefined}
          actions={narrow && picked > 0 && acting}
          empty={
            hosts.data && hosts.data.total > 0 ? (
              <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
            ) : filtered ? (
              <EmptyState title="No host matches" joke="These are not the droids you are looking for." action={<Button onClick={() => setAll('')}>Show all hosts</Button>}>
                Services that somebody else runs are under{' '}
                <Link to="/outside" className="text-brand hover:underline">
                  Outside services
                </Link>
                .
              </EmptyState>
            ) : (
              <EmptyState title="No hosts yet" joke="The Eye has nothing to look at. It is getting restless.">Everything Sentinel watches is a host: a switch, a server, a website, a domain name. Add the first one under Configure &gt; Add host.</EmptyState>
            )
          }
        />
      </div>
      {editing && (
        <BulkEditDialog
          hosts={[...selected]}
          onClose={() => setEditing(false)}
          onDone={(n) => {
            setEditing(false)
            setSelected(new Set())
            toast.push({ kind: 'success', title: `${n} ${n === 1 ? 'host' : 'hosts'} changed` })
          }}
        />
      )}
    </div>
  )
}
