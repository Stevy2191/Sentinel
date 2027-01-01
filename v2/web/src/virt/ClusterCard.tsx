import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { StateBadge } from '../status/StateBadge'
import { bytes, count, uptime } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import { Bar } from './Bar'
import { SameDialog } from './SameDialog'
import { pct, type VirtCluster, type VirtNode } from './virt'

const HEAD = 'py-1.5 pr-4 font-medium'
const CELL = 'py-2.5 pr-4'

/** A cluster with its nodes and what they store on. */
export function ClusterCard({ cluster: c }: { cluster: VirtCluster }) {
  const quiet = c.state === 'critical'
  const updates = c.nodes.some((n) => n.updates !== null)
  return (
    <Card
      title={c.name}
      detail={`${c.app_name}${c.version ? ` ${c.version}` : ''}`}
      actions={
        <>
          {c.read_at && (
            <span className="text-muted">
              read <Time at={c.read_at} style="relative" />
            </span>
          )}
          <a href={c.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
            Open {c.app_name} <span aria-hidden>↗</span>
          </a>
          <Link to={`/hosts/${c.id}`} className="text-brand hover:underline">
            Checks
          </Link>
        </>
      }
    >
      <div className="mb-4 flex flex-wrap items-center gap-2 text-sm">
        {quiet && <StateBadge of="service" state={c.state} />}
        {quiet && <span>{c.output}</span>}
        {c.quorum !== null && <Chip kind={c.quorum ? 'ok' : 'crit'}>{c.quorum ? '✓ Quorum' : '✕ No quorum'}</Chip>}
        {c.ceph && <Chip kind={c.ceph === 'HEALTH_OK' ? 'ok' : c.ceph === 'HEALTH_WARN' ? 'warn' : 'crit'}>{c.ceph === 'HEALTH_OK' ? '✓ Ceph' : c.ceph === 'HEALTH_WARN' ? '▲ Ceph has warnings' : '✕ Ceph has errors'}</Chip>}
        {!!c.not_backed_up && (
          <Link to={`?tab=machines&backup=none&cluster=${c.id}`}>
            <Chip kind="warn">▲ {count(c.not_backed_up, 'machine')} without a backup job</Chip>
          </Link>
        )}
      </div>
      <div className="overflow-x-auto">
        <table className="w-full min-w-[56rem] text-sm" aria-label={`Nodes of ${c.name}`}>
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className={HEAD}>Node</th>
              <th className={HEAD}>State</th>
              <th className={HEAD}>CPU</th>
              <th className={HEAD}>Memory</th>
              <th className={HEAD}>System disk</th>
              <th className={HEAD}>Machines</th>
              <th className={HEAD}>Up for</th>
              {updates && <th className="py-1.5 font-medium">Updates</th>}
            </tr>
          </thead>
          <tbody>
            {c.nodes.map((n) => (
              <tr key={n.id} className="border-b border-line/60 last:border-0">
                <th scope="row" className={`${CELL} text-left font-medium`}>
                  <NodeName node={n} cluster={c} />
                </th>
                <td className={CELL}>{n.online ? <Chip kind="ok">✓ Online</Chip> : <Chip kind="crit">✕ Offline</Chip>}</td>
                <td className={CELL}>
                  <Bar percent={n.online ? n.cpu_pct : null}>{n.cpus && `of ${n.cpus}`}</Bar>
                </td>
                <td className={CELL}>
                  <Bar percent={n.online ? pct(n.memory_used, n.memory_total) : null}>{n.memory_total && `of ${bytes(n.memory_total)}`}</Bar>
                </td>
                <td className={CELL}>
                  <Bar percent={n.online ? pct(n.disk_used, n.disk_total) : null}>{n.disk_total && `of ${bytes(n.disk_total)}`}</Bar>
                </td>
                <td className={`${CELL} whitespace-nowrap`}>
                  <Link to={`?tab=machines&node=${encodeURIComponent(n.name)}&cluster=${c.id}`} className="text-brand hover:underline">
                    {n.running} of {n.machines}
                  </Link>{' '}
                  <span className="text-muted">running</span>
                </td>
                <td className={`${CELL} whitespace-nowrap`}>{n.online && n.uptime !== null ? uptime(n.uptime) : '—'}</td>
                {updates && <td className="whitespace-nowrap py-2.5">{n.updates === null ? '—' : n.updates === 0 ? 'None' : `${n.updates} waiting`}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {c.storages.length > 0 && (
        <div className="mt-5 overflow-x-auto">
          <table className="w-full min-w-[40rem] text-sm" aria-label={`Storage of ${c.name}`}>
            <thead>
              <tr className="border-b border-line text-left text-xs text-muted">
                <th className={HEAD}>Storage</th>
                <th className={HEAD}>On</th>
                <th className={HEAD}>Type</th>
                <th className={HEAD}>Used</th>
                <th className="py-1.5 font-medium">State</th>
              </tr>
            </thead>
            <tbody>
              {c.storages.map((s) => (
                <tr key={s.id} className="border-b border-line/60 last:border-0">
                  <th scope="row" className={`${CELL} text-left font-medium`}>
                    {s.service_id ? (
                      <Link to={`/services/${s.service_id}`} className="text-brand hover:underline">
                        {s.name}
                      </Link>
                    ) : (
                      s.name
                    )}
                  </th>
                  <td className={CELL}>{s.node ?? 'All nodes'}</td>
                  <td className={CELL}>{s.kind}</td>
                  <td className={CELL}>
                    <Bar percent={s.active ? pct(s.used, s.total) : null} state={s.state}>
                      {s.used !== null && s.total !== null && `${bytes(s.used)} of ${bytes(s.total)}`}
                    </Bar>
                  </td>
                  <td className="py-2.5">{!s.active ? <Chip kind="crit">✕ Not reachable</Chip> : s.health && s.health !== 'ONLINE' ? <Chip kind={s.health === 'DEGRADED' ? 'warn' : 'crit'}>{`${s.health === 'DEGRADED' ? '▲' : '✕'} ${s.health}`}</Chip> : <Chip kind="ok">✓ OK</Chip>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}

/** The host that a node is; one that is none yet can be added. */
function NodeName({ node: n, cluster }: { node: VirtNode; cluster: VirtCluster }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const client = useQueryClient()
  const toast = useToast()
  const [asking, setAsking] = useState(false)
  const add = useMutation({
    mutationFn: () => api<{ name: string }>('POST', `/virtualization/nodes/${n.id}/add`, {}),
    onSuccess: async (host) => {
      toast.push({ kind: 'success', title: `${host.name} was added` })
      await client.invalidateQueries()
    },
    onError: (e) => toast.push({ kind: 'error', title: `${n.name} was not added`, detail: e.message }),
  })
  if (n.host)
    return (
      <Link to={`/hosts/${n.host.id}`} className="text-brand hover:underline">
        {n.name}
      </Link>
    )
  return (
    <span className="flex items-center gap-2">
      {n.name}
      {mayEdit && !n.hidden && (
        <Button size="sm" busy={add.isPending} onClick={() => (n.same ? setAsking(true) : add.mutate())}>
          {n.same ? `Is it ${n.same.name}?` : 'Add'}
        </Button>
      )}
      {asking && n.same && <SameDialog what="nodes" id={n.id} name={n.name} host={n.same} by={null} facts={[['Cluster', cluster.name]]} onClose={() => setAsking(false)} />}
    </span>
  )
}
