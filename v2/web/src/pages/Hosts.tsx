import { useMemo } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { useHiddenColumns } from '../list/columns'
import { ColumnPicker, DataTable, type DataColumn } from '../list/DataTable'
import { SearchFilter, SelectFilter, SiteFilter } from '../list/Filters'
import { listQuery, useListState, writeList } from '../list/list-state'
import { SavedViews } from '../list/SavedViews'
import { LIVE } from '../live/live'
import { HoverGraph } from '../status/HoverGraph'
import { ServiceCounts } from '../status/ServiceCounts'
import { StateBadge } from '../status/StateBadge'
import type { HostStatus, PageOf } from '../status/types'
import { Time } from '../time/Time'
import { Button } from '../ui'

const FILTERS = ['q', 'state', 'folder_id'] as const
const SORTS = ['state', 'name', 'address', 'site', 'since']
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
  { key: 'state', header: 'State', sortable: true, fixed: true, className: 'w-32', render: (h) => <StateBadge of="host" state={h.state} soft={h.soft} services={h.services} /> },
  {
    key: 'name',
    header: 'Host',
    sortable: true,
    fixed: true,
    render: (h) => (
      <HoverGraph of={{ host: h.id }}>
        <Link to={`/services?host_id=${h.id}`} className="font-medium text-brand hover:underline">
          {h.name}
        </Link>
      </HoverGraph>
    ),
  },
  { key: 'address', header: 'Address', sortable: true, render: (h) => <span className="font-mono text-xs">{h.address ?? h.dns_name ?? '—'}</span> },
  { key: 'site', header: 'Site', sortable: true, render: (h) => h.site?.name ?? '—' },
  { key: 'services', header: 'Services', render: (h) => <ServiceCounts of={h.services} /> },
  { key: 'since', header: 'Since', sortable: true, render: (h) => (h.since ? <Time at={h.since} style="relative" /> : '—') },
  { key: 'last_check', header: 'Checked', render: (h) => <span className="text-muted">{h.last_check ? <Time at={h.last_check} style="relative" /> : '—'}</span> },
  { key: 'output', header: 'Output', className: 'min-w-64', render: (h) => <span className="line-clamp-2 break-words">{h.output || '—'}</span> },
  {
    key: 'labels',
    header: 'Labels',
    render: (h) => (
      <span className="flex flex-wrap gap-1">
        {h.labels.length === 0 && '—'}
        {h.labels.map((l) => (
          <span key={l} className="rounded-full bg-raised px-2 py-0.5 text-xs">
            {l}
          </span>
        ))}
      </span>
    ),
  },
]

export function Hosts() {
  const { state, setFilters, setSort, setPage, setAll } = useListState(FILTERS, SORTS)
  const { hidden, toggle } = useHiddenColumns('hosts', ['last_check', 'output'])
  const query = listQuery(state)
  const hosts = useQuery({
    queryKey: ['status', 'hosts', query],
    queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const current = useMemo(() => writeList(state).toString(), [state])
  const filtered = Object.values(state.filters).some(Boolean)
  return (
    <div className="flex h-full flex-col gap-4">
      <PageHeader title="Hosts" detail={hosts.data?.total.toLocaleString('en-US')} />
      <div className="flex flex-wrap items-center gap-2" role="search" aria-label="Filter the hosts">
        <SearchFilter value={state.filters.q} onChange={(q) => setFilters({ q })} placeholder="Name, address or label" />
        <SelectFilter label="State" value={state.filters.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        <SiteFilter value={state.filters.folder_id} onChange={(v) => setFilters({ folder_id: v })} />
        <div className="flex gap-2 sm:ml-auto">
          <ColumnPicker columns={COLUMNS} hidden={hidden} onToggle={toggle} />
          <SavedViews page="hosts" current={current} onPick={setAll} />
        </div>
      </div>
      <div className="min-h-72 flex-1">
        <DataTable
          label="Hosts"
          noun="hosts"
          columns={COLUMNS}
          hidden={hidden}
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
          empty={
            hosts.data && hosts.data.total > 0 ? (
              <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
            ) : filtered ? (
              <EmptyState title="No host matches" action={<Button onClick={() => setAll('')}>Show all hosts</Button>} />
            ) : (
              <EmptyState title="No hosts yet">Everything Sentinel watches is a host: a switch, a server, a website. Add the first one under Configure &gt; Add device.</EmptyState>
            )
          }
        />
      </div>
    </div>
  )
}
