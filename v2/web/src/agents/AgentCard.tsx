import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { useDeviceValues } from '../devices/ports'
import { bytes, count } from '../system/health'
import { formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { Card, cx } from '../ui'
import { clockText, valueOf, type Server } from './server'

/** How the agent itself is doing. */
export function AgentCard({ host, server }: { host: number; server: Server }) {
  const values = useDeviceValues(host).data
  const [cpu, memory, waiting, clock, people] = ['agent_cpu', 'agent_memory', 'agent_waiting', 'clock_difference', 'signed_in_users'].map((m) => valueOf(values, m)?.value ?? null)
  const rows: Array<[string, ReactNode]> = [
    [
      'Last report',
      <span key="seen" className={cx(server.silent && 'text-crit')}>
        {server.silent && '✕ Silent, '}
        <Time at={server.last_seen_at} style="relative" />
      </span>,
    ],
    ['Version', server.version],
    ['Its own use', cpu != null && memory != null && !server.silent ? `${formatValue(cpu, '%')} CPU, ${bytes(memory)} memory` : null],
    ['Reports waiting', waiting ? waiting.toLocaleString('en-US') : null],
    ['Clock', clock != null && !server.silent ? clockText(clock) : null],
    ['Signed in now', people == null || server.silent ? null : people === 0 ? 'Nobody' : count(people, 'user')],
  ]
  return (
    <Card
      title="Agent"
      actions={
        <Link to="/hosts/agents" className="text-brand hover:underline">
          All agents
        </Link>
      }
    >
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="break-words">{v}</dd>
            </div>
          ))}
      </dl>
    </Card>
  )
}
