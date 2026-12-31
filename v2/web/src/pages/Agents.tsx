import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { HostsTabs } from '../agents/HostsTabs'
import { RemoveAgentDialog } from '../agents/RemoveAgentDialog'
import { WaitingAgents } from '../agents/WaitingAgents'
import { canUpdate, lookOf, reasonOf, useAgents, type Agent, type AgentLook } from '../agents/agents'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { helpPath } from '../help/data'
import { DataTable, type DataColumn } from '../list/DataTable'
import { SiftBar } from '../list/SiftBar'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { Button, Popover, buttonClass, useToast } from '../ui'
import { Chip } from '../ui/Chip'

const LOOKS: Record<Exclude<AgentLook, 'waiting'>, { kind: 'ok' | 'warn' | 'crit'; icon: string; word: string }> = {
  reports: { kind: 'ok', icon: '✓', word: 'Reports' },
  silent: { kind: 'crit', icon: '✕', word: 'Silent' },
  renew: { kind: 'warn', icon: '!', word: 'Needs a new key' },
  revoked: { kind: 'warn', icon: '✕', word: 'Removed' },
}

const LOOK_ORDER = ['silent', 'renew', 'reports', 'revoked']
const FACETS: Facet<Agent>[] = [
  {
    key: 'state',
    label: 'State',
    of: (a) => {
      const look = lookOf(a)
      return look === 'waiting' ? null : { key: look, name: LOOKS[look].word }
    },
  },
  { key: 'os', label: 'System', none: 'Not known', of: (a) => (a.os_name ? { key: a.os_name, name: a.os_name } : null) },
  { key: 'version', label: 'Version', of: (a) => ({ key: a.version, name: a.version }) },
]
const SEARCH = (a: Agent) => [a.host?.name, a.hostname, a.own_address, a.address, a.os_name, a.version]
const BY_NAME = { key: 'host', dir: 'asc' } as const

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

/** Its version, and what there is to say about an update. */
function Version({ agent: a }: { agent: Agent }) {
  const chip = {
    available: ['warn', 'Update', 'Sentinel has a newer agent. Choose More, Update.'],
    by_hand: ['warn', 'Update', 'Sentinel has a newer agent. This one cannot update itself yet: run the install command on the server once more, without a token.'],
    going: ['brand', 'Updating…', 'It gets the new agent, starts again and reports.'],
    failed: ['crit', 'Update failed', a.update_failed ?? ''],
  } as const
  const now = a.update && a.update !== 'current' ? chip[a.update] : undefined
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      {a.version}
      {now && (
        <span title={now[2]}>
          <Chip kind={now[0]}>{now[1]}</Chip>
        </span>
      )}
    </span>
  )
}

const COLUMNS: DataColumn<Agent>[] = [
  {
    key: 'host',
    header: 'Host',
    fixed: true,
    phone: 'title',
    value: (a) => a.host?.name ?? a.hostname,
    render: (a) =>
      a.host ? (
        <Link to={`/hosts/${a.host.id}`} className="font-medium text-brand hover:underline">
          {a.host.name}
        </Link>
      ) : (
        a.hostname || '—'
      ),
  },
  { key: 'state', header: 'State', phone: 'mark', value: (a) => LOOK_ORDER.indexOf(lookOf(a)), render: (a) => <State agent={a} /> },
  { key: 'os', header: 'System', value: (a) => a.os_name || null, render: (a) => a.os_name || '—' },
  { key: 'address', header: 'Address', value: (a) => a.own_address ?? a.address, render: (a) => <span className="font-mono text-xs" title={a.address ? `Connects from ${a.address}` : undefined}>{a.own_address ?? a.address ?? '—'}</span> },
  { key: 'version', header: 'Version', phone: 'small', value: (a) => a.version, render: (a) => <Version agent={a} /> },
  { key: 'seen', header: 'Last report', phone: 'small', value: (a) => Date.parse(a.last_seen_at), render: (a) => <Time at={a.last_seen_at} style="relative" /> },
  { key: 'cpu', header: 'Own CPU', phone: 'small', value: (a) => a.cpu_percent, render: (a) => (a.cpu_percent === null ? '—' : formatValue(a.cpu_percent, '%')) },
  { key: 'memory', header: 'Own memory', phone: 'small', value: (a) => a.memory_bytes, render: (a) => (a.memory_bytes === null ? '—' : formatValue(a.memory_bytes, 'B')) },
]

/** The agents on servers: who waits to be let in, and how the others are. */
export function Agents() {
  const client = useQueryClient()
  const toast = useToast()
  const mayEdit = can(useMe(), 'inventory.edit')
  const agents = useAgents(30_000)
  const [asking, setAsking] = useState<{ agent: Agent; what: 'remove' | 'new-key' }>()
  const [updating, setUpdating] = useState<Agent[]>()
  const waiting = agents.data?.filter((a) => a.state === 'waiting') ?? []
  const known = agents.data?.filter((a) => a.state !== 'waiting')
  const list = useSifted({ rows: known, columns: COLUMNS, facets: FACETS, search: SEARCH, usual: BY_NAME })
  const trusted = known?.filter((a) => a.state !== 'revoked').length ?? 0
  const reporting = known?.filter((a) => lookOf(a) === 'reports').length ?? 0
  const act = useMutation({
    mutationFn: (agent: Agent) => api('POST', `/agents/${agent.id}/new-key`),
    onSuccess: async (_, agent) => {
      await client.invalidateQueries()
      setAsking(undefined)
      toast.push({ kind: 'success', title: `${agent.hostname} makes a new key`, detail: 'Then it waits here for your approval.' })
    },
  })
  const ask = (agent: Agent, what: 'remove' | 'new-key') => {
    act.reset()
    setAsking({ agent, what })
  }
  const behind = known?.filter(canUpdate) ?? []
  const update = useMutation({
    mutationFn: (which: Agent[]) => api<{ started: number }>('POST', '/agents/update', { agents: which.map((a) => a.id) }),
    onSuccess: async ({ started }) => {
      await client.invalidateQueries({ queryKey: ['agents'] })
      setUpdating(undefined)
      toast.push({ kind: 'success', title: started === 1 ? 'The agent is being updated' : `${started} agents are being updated`, detail: 'This takes a minute or two.' })
    },
  })
  const askUpdate = (which: Agent[]) => {
    update.reset()
    setUpdating(which)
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
              {canUpdate(a) && (
                <li>
                  <button
                    type="button"
                    className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised"
                    onClick={() => {
                      close()
                      askUpdate([a])
                    }}
                  >
                    <span className="block font-medium">Update…</span>
                    <span className="block text-xs text-muted">Sentinel has a newer agent.</span>
                  </button>
                </li>
              )}
              {(
                [
                  ['remove', 'Remove the agent…', 'The host and its history stay.'],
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
          {mayEdit && behind.length > 0 && (
            <Button onClick={() => askUpdate(behind)}>
              {behind.length === 1 ? 'Update 1 agent' : `Update ${behind.length.toLocaleString('en-US')} agents`}
            </Button>
          )}
          {mayEdit && add}
        </div>
      </HostsTabs>
      {waiting.length > 0 && <WaitingAgents agents={waiting} mayEdit={mayEdit} />}
      {!!known?.length && <SiftBar label="Filter the agents" placeholder="Host, address, system or version" bar={list.bar} columns={COLUMNS} />}
      <div className="flex-1 md:min-h-72">
        <DataTable
          label="Agents"
          noun="agents"
          columns={mayEdit ? [...COLUMNS, buttons] : COLUMNS}
          hidden={[]}
          {...list.table}
          rowKey={(a) => a.id}
          error={agents.error}
          onRetry={() => void agents.refetch()}
          empty={
            known && known.length > 0 ? (
              <EmptyState title="No agent matches" joke="Too good at hiding. As agents should be." action={<Button onClick={list.clear}>Show all agents</Button>} />
            ) : (
              <EmptyState title="No agent reports yet" joke="Your mission, should you choose to accept it: install one." action={mayEdit && waiting.length === 0 && add}>
                An agent is a small program on a server. It tells Sentinel about its CPU, memory, disks and more.
              </EmptyState>
            )
          }
        />
      </div>
      {updating && (
        <Confirm
          title={updating.length === 1 ? `Update the agent of ${updating[0]?.host?.name ?? updating[0]?.hostname}?` : `Update ${updating.length.toLocaleString('en-US')} agents?`}
          action="Update"
          busy={update.isPending}
          error={update.error}
          onConfirm={() => update.mutate(updating)}
          onClose={() => setUpdating(undefined)}
        >
          {updating.length > 1 && 'One goes first. The others follow when it reports again. '}
          The agent starts again, and the server itself does not. If the new agent does not reach Sentinel within 5 minutes, the old one comes back.
        </Confirm>
      )}
      {asking?.what === 'remove' && <RemoveAgentDialog agent={asking.agent.id} name={asking.agent.host?.name ?? asking.agent.hostname} os={asking.agent.os} osName={asking.agent.os_name} onClose={() => setAsking(undefined)} />}
      {asking?.what === 'new-key' && (
        <Confirm title={`A new key for ${asking.agent.host?.name ?? asking.agent.hostname}?`} action="Ask for a new key" danger={false} busy={act.isPending} error={act.error} onConfirm={() => act.mutate(asking.agent)} onClose={() => setAsking(undefined)}>
          The agent makes a new key and waits for your approval. Nothing it sends is kept until then.
        </Confirm>
      )}
    </div>
  )
}
