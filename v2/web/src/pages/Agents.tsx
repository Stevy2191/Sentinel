import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { HostsTabs } from '../agents/HostsTabs'
import { WaitingAgents } from '../agents/WaitingAgents'
import { byName, lookOf, matches, reasonOf, useAgents, type Agent, type AgentLook } from '../agents/agents'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { helpPath } from '../help/data'
import { DataTable, type DataColumn } from '../list/DataTable'
import { FilterBar, SearchFilter, SelectFilter } from '../list/Filters'
import { PAGE_SIZE, useListState } from '../list/list-state'
import { formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { Button, Popover, buttonClass, useToast } from '../ui'
import { Chip } from '../ui/Chip'

const LOOKS: Record<Exclude<AgentLook, 'waiting'>, { kind: 'ok' | 'warn' | 'crit'; icon: string; word: string }> = {
  reports: { kind: 'ok', icon: '✓', word: 'Reports' },
  silent: { kind: 'crit', icon: '✕', word: 'Silent' },
  renew: { kind: 'warn', icon: '!', word: 'Needs a new key' },
  revoked: { kind: 'warn', icon: '✕', word: 'Revoked' },
}

const FILTERS = ['q', 'state'] as const
const SORTS: string[] = []

function State({ agent }: { agent: Agent }) {
  const look = lookOf(agent)
  if (look === 'waiting') return null
  const { kind, icon, word } = LOOKS[look]
  return (
    <span title={agent.reason ? reasonOf(agent.reason).long : undefined}>
      <Chip kind={kind}>
        <span aria-hidden>{icon}</span> {word}
      </Chip>
    </span>
  )
}

const COLUMNS: DataColumn<Agent>[] = [
  {
    key: 'host',
    header: 'Host',
    fixed: true,
    phone: 'title',
    render: (a) =>
      a.host ? (
        <Link to={`/hosts/${a.host.id}`} className="font-medium text-brand hover:underline">
          {a.host.name}
        </Link>
      ) : (
        a.hostname || '—'
      ),
  },
  { key: 'state', header: 'State', phone: 'mark', render: (a) => <State agent={a} /> },
  { key: 'os', header: 'System', render: (a) => a.os_name || '—' },
  { key: 'address', header: 'Address', render: (a) => <span className="font-mono text-xs" title={a.address ? `Connects from ${a.address}` : undefined}>{a.own_address ?? a.address ?? '—'}</span> },
  { key: 'version', header: 'Version', phone: 'small', render: (a) => a.version },
  { key: 'seen', header: 'Last report', phone: 'small', render: (a) => <Time at={a.last_seen_at} style="relative" /> },
  { key: 'cpu', header: 'Own CPU', phone: 'small', render: (a) => (a.cpu_percent === null ? '—' : formatValue(a.cpu_percent, '%')) },
  { key: 'memory', header: 'Own memory', phone: 'small', render: (a) => (a.memory_bytes === null ? '—' : formatValue(a.memory_bytes, 'B')) },
]

/** The agents on servers: who waits to be let in, and how the others are. */
export function Agents() {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const mayEdit = can(useMe(), 'inventory.edit')
  const { state, setFilters, setPage, setAll } = useListState(FILTERS, SORTS)
  const agents = useAgents(30_000)
  const [asking, setAsking] = useState<{ agent: Agent; what: 'revoke' | 'new-key' }>()
  const waiting = agents.data?.filter((a) => a.state === 'waiting') ?? []
  const known = agents.data?.filter((a) => a.state !== 'waiting')
  const rows = known?.filter((a) => matches(a, state.filters.q) && (!state.filters.state || lookOf(a) === state.filters.state)).sort(byName)
  const trusted = known?.filter((a) => a.state !== 'revoked').length ?? 0
  const reporting = known?.filter((a) => lookOf(a) === 'reports').length ?? 0
  const act = useMutation({
    mutationFn: ({ agent, what }: NonNullable<typeof asking>) => guard(() => api('POST', `/agents/${agent.id}/${what}`)),
    onSuccess: async (_, { agent, what }) => {
      await client.invalidateQueries()
      setAsking(undefined)
      if (what === 'new-key') toast.push({ kind: 'success', title: `${agent.hostname} makes a new key`, detail: 'Then it waits here for your approval.' })
    },
  })
  const ask = (agent: Agent, what: 'revoke' | 'new-key') => {
    act.reset()
    setAsking({ agent, what })
  }
  const buttons: DataColumn<Agent> = {
    key: 'actions',
    header: '',
    className: 'whitespace-nowrap text-right',
    blank: (a) => a.state === 'revoked',
    render: (a) =>
      a.state !== 'revoked' && (
        <Popover label="More" title={`Agent of ${a.host?.name ?? a.hostname}`} align="right">
          {(close) => (
            <ul>
              {(
                [
                  ['revoke', 'Revoke…', 'Sentinel refuses what it sends.'],
                  ...(a.state === 'trusted' ? [['new-key', 'New key…', 'If its key may be in wrong hands.'] as const] : []),
                ] as const
              ).map(([what, label, about]) => (
                <li key={what}>
                  <button
                    type="button"
                    className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised"
                    onClick={() => {
                      close()
                      ask(a, what)
                    }}
                  >
                    <span className="block font-medium">{label}</span>
                    <span className="block text-xs text-muted">{about}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </Popover>
      ),
  }
  const add = (
    <Link to="/config/hosts/new?what=server" className={buttonClass('primary')}>
      Add a server
    </Link>
  )
  return (
    <div data-full className="flex flex-col gap-3 md:h-full">
      <HostsTabs at="agents">
        {trusted > 0 && (
          <span className="text-sm text-muted">
            {reporting.toLocaleString('en-US')} of {trusted.toLocaleString('en-US')} report
          </span>
        )}
        <div className="ml-auto flex flex-wrap items-center justify-end gap-x-3 gap-y-2">
          <Link to={helpPath('install-the-agent')} className="text-sm text-brand hover:underline">
            Install, update or remove an agent
          </Link>
          {mayEdit && add}
        </div>
      </HostsTabs>
      {waiting.length > 0 && <WaitingAgents agents={waiting} mayEdit={mayEdit} />}
      <FilterBar label="Filter the agents" on={state.filters.state ? 1 : 0} search={<SearchFilter value={state.filters.q} onChange={(q) => setFilters({ q })} placeholder="Host, address, system or version" />}>
        <SelectFilter label="State" value={state.filters.state} onChange={(v) => setFilters({ state: v })} options={Object.entries(LOOKS).map(([value, l]) => ({ value, label: l.word }))} />
      </FilterBar>
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Agents"
          noun="agents"
          columns={mayEdit ? [...COLUMNS, buttons] : COLUMNS}
          hidden={[]}
          rows={rows?.slice((state.page - 1) * PAGE_SIZE, state.page * PAGE_SIZE)}
          total={rows?.length}
          rowKey={(a) => a.id}
          sort={null}
          onSort={() => {}}
          page={state.page}
          onPage={setPage}
          error={agents.error}
          onRetry={() => void agents.refetch()}
          empty={
            known && known.length > 0 ? (
              <EmptyState title="No agent matches" action={<Button onClick={() => setAll('')}>Show all agents</Button>} />
            ) : (
              <EmptyState title="No agent reports yet" action={mayEdit && waiting.length === 0 && add}>
                An agent is a small program on a server. It tells Sentinel about its CPU, memory, disks and more.
              </EmptyState>
            )
          }
        />
      </div>
      {asking && (
        <Confirm
          title={asking.what === 'revoke' ? `Revoke the agent of ${asking.agent.host?.name ?? asking.agent.hostname}?` : `A new key for ${asking.agent.host?.name ?? asking.agent.hostname}?`}
          action={asking.what === 'revoke' ? 'Revoke' : 'Ask for a new key'}
          danger={asking.what === 'revoke'}
          busy={act.isPending}
          error={act.error}
          onConfirm={() => act.mutate(asking)}
          onClose={() => setAsking(undefined)}
        >
          {asking.what === 'revoke'
            ? 'Sentinel refuses everything it sends from now on. The host and its history stay. To use the agent again, install it with a new token.'
            : 'The agent makes a new key and waits for your approval. Nothing it sends is kept until then.'}
        </Confirm>
      )}
    </div>
  )
}
