import { useMemo } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'
import { useHiddenColumns } from '../list/columns'
import { ColumnPicker, DataTable, ListSort, type DataColumn } from '../list/DataTable'
import { FilterBar, SearchFilter, SelectFilter, SiteFilter } from '../list/Filters'
import { listQuery, useListState, writeList } from '../list/list-state'
import { SavedViews } from '../list/SavedViews'
import { TagFilter } from '../list/TagFilter'
import { LIVE } from '../live/live'
import { HoverGraph } from '../status/HoverGraph'
import { PlannedMark } from '../downtime/PlannedMark'
import { StateBadge } from '../status/StateBadge'
import type { PageOf, ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Button, buttonClass } from '../ui'

const FILTERS = ['q', 'state', 'kind', 'folder_id', 'tag', 'group', 'host_id'] as const
const SORTS = ['state', 'host', 'name', 'kind', 'since', 'last_check']
const STATES = [
  { value: 'critical,warning,unknown', label: 'not OK' },
  { value: 'critical', label: 'critical' },
  { value: 'warning', label: 'warning' },
  { value: 'unknown', label: 'unknown' },
  { value: 'ok', label: 'OK' },
  { value: 'pending', label: 'pending' },
  { value: 'paused', label: 'paused' },
  { value: 'disabled', label: 'disabled' },
]
const KINDS = [
  { value: 'icmp', label: 'Ping' },
  { value: 'latency', label: 'Latency' },
  { value: 'vendor', label: 'Vendor status' },
  { value: 'tcp', label: 'Port' },
  { value: 'http', label: 'Website' },
  { value: 'tls', label: 'Certificate' },
  { value: 'dns', label: 'DNS' },
  { value: 'domain', label: 'Domain expiry' },
  { value: 'push', label: 'Push' },
  { value: 'snmp', label: 'SNMP' },
  { value: 'agent', label: 'Agent' },
  { value: 'date', label: 'Reminder' },
  { value: 'self', label: 'Part of Sentinel' },
]

const COLUMNS: DataColumn<ServiceStatus>[] = [
  {
    key: 'state',
    header: 'State',
    sortable: true,
    fixed: true,
    phone: 'mark',
    className: 'w-52',
    render: (s) => (
      <span className="flex flex-wrap items-center gap-1.5">
        <StateBadge of="service" state={s.state} soft={s.soft} />
        {s.in_downtime && <PlannedMark host={s.host.id} />}
      </span>
    ),
  },
  {
    key: 'host',
    header: 'Host',
    phone: 'line',
    sortable: true,
    fixed: true,
    render: (s) => (
      <Link to={`/hosts/${s.host.id}`} className="font-medium text-brand hover:underline">
        {s.host.name}
      </Link>
    ),
  },
  {
    key: 'name',
    header: 'Service',
    phone: 'title',
    sortable: true,
    fixed: true,
    render: (s) => (
      <HoverGraph of={{ service: s.id }}>
        <Link to={`/services/${s.id}`} className="font-medium text-brand hover:underline">
          {s.name}
        </Link>
      </HoverGraph>
    ),
  },
  { key: 'kind', header: 'Kind', sortable: true, phone: 'small', render: (s) => KINDS.find((k) => k.value === s.kind)?.label ?? s.kind },
  { key: 'site', header: 'Site', phone: 'small', render: (s) => s.site?.name ?? '—' },
  { key: 'output', header: 'Output', phone: 'line', blank: (s) => !s.output, className: 'min-w-64', render: (s) => <span className="line-clamp-2 break-words">{s.output || '—'}</span> },
  { key: 'since', header: 'Since', sortable: true, phone: 'small', render: (s) => (s.since ? <Time at={s.since} style="relative" /> : '—') },
  { key: 'last_check', header: 'Checked', sortable: true, phone: 'small', render: (s) => <span className="text-muted">{s.last_check ? <Time at={s.last_check} style="relative" /> : '—'}</span> },
]

export function Services() {
  const { state, setFilters, setSort, sortBy, setPage, setAll } = useListState(FILTERS, SORTS)
  const { hidden, toggle } = useHiddenColumns('services', ['kind', 'site'])
  // Outside services have a page of their own; their checks are here only for
  // one that is asked for.
  const query = `${listQuery(state)}${state.filters.host_id ? '' : '&outside=false'}`
  const services = useQuery({
    queryKey: ['status', 'services', query],
    queryFn: ({ signal }) => api<PageOf<ServiceStatus>>('GET', `/status/services?${query}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const host = state.filters.host_id
  const hostName = useQuery({
    queryKey: ['hosts', host],
    queryFn: ({ signal }) => api<{ name: string }>('GET', `/hosts/${host}`, undefined, signal),
    enabled: /^\d+$/.test(host),
  })
  const current = useMemo(() => writeList(state).toString(), [state])
  const filtered = Object.entries(state.filters).some(([k, v]) => k !== 'group' && v)
  const group = state.filters.group
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader title="Services" detail={services.data?.total.toLocaleString('en-US')} />
      <FilterBar
        label="Filter the services"
        on={[state.filters.state, state.filters.kind, state.filters.folder_id, state.filters.tag].filter(Boolean).length}
        search={<SearchFilter value={state.filters.q} onChange={(q) => setFilters({ q })} placeholder="Service or host" />}
        chosen={
          host && (
            <button
              type="button"
              onClick={() => setFilters({ host_id: '' })}
              aria-label="Show the services of all hosts"
              className="flex h-10 items-center gap-2 rounded-md bg-nav-active px-3 text-sm hover:bg-nav-active/80"
            >
              Host: {hostName.data?.name ?? '…'}
              <span aria-hidden>✕</span>
            </button>
          )
        }
        more={
          <>
            <div className="flex flex-wrap gap-2 max-md:contents sm:ml-auto">
              <SelectFilter
                label="Group by"
                none="nothing"
                value={state.filters.group}
                onChange={(v) => setFilters({ group: v })}
                options={[
                  { value: 'host', label: 'host' },
                  { value: 'site', label: 'site' },
                ]}
              />
              <ColumnPicker columns={COLUMNS} hidden={hidden} onToggle={toggle} />
              <SavedViews page="services" current={current} onPick={setAll} />
            </div>
            <ListSort columns={COLUMNS} sort={state.sort} onSort={sortBy} />
          </>
        }
      >
        <SelectFilter label="State" value={state.filters.state} onChange={(v) => setFilters({ state: v })} options={STATES} />
        <SelectFilter label="Kind" value={state.filters.kind} onChange={(v) => setFilters({ kind: v })} options={KINDS} />
        <SiteFilter value={state.filters.folder_id} onChange={(v) => setFilters({ folder_id: v })} />
        <TagFilter value={state.filters.tag} onChange={(v) => setFilters({ tag: v })} />
      </FilterBar>
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Services"
          noun="services"
          columns={COLUMNS}
          // The headings say it already.
          hidden={group === 'site' ? [...hidden, 'site'] : hidden}
          rows={services.data?.items}
          total={services.data?.total}
          rowKey={(s) => s.id}
          sort={state.sort}
          onSort={setSort}
          page={state.page}
          onPage={setPage}
          error={services.error}
          onRetry={() => void services.refetch()}
          stale={services.isPlaceholderData}
          groupOf={
            group === 'host'
              ? (s) => ({ key: s.host.id, name: s.host.name, total: s.group_total })
              : group === 'site'
                ? (s) => ({ key: s.site?.id ?? 0, name: s.site?.name ?? 'No site', total: s.group_total })
                : undefined
          }
          actions={
            <a href={`/api/v2/status/services.csv?${query}`} download className={buttonClass('secondary', 'sm')}>
              Export CSV
            </a>
          }
          empty={
            services.data && services.data.total > 0 ? (
              <EmptyState title="This page is empty" action={<Button onClick={() => setPage(1)}>Go to the first page</Button>} />
            ) : filtered ? (
              <EmptyState title="No service matches" joke="404: service not found. Neither was the waiter." action={<Button onClick={() => setAll('')}>Show all services</Button>} />
            ) : (
              <EmptyState title="No services yet" joke="No services, no outages. A bold strategy.">A service is one thing checked on a host, such as a website or a port. Add services to a host to see them here.</EmptyState>
            )
          }
        />
      </div>
    </div>
  )
}
