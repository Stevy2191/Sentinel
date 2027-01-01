import { useState } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Facts } from '../problems/Facts'
import { bytes } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card, Modal, ScrollBox } from '../ui'
import { Chip } from '../ui/Chip'
import { useDecide } from './use-decide'
import { KIND, STATUS, useHostVirt, type MachineOfHost, type NodeOfHost } from './virt'

/** What a hypervisor says of this host: where it runs, or what runs on it. */
export function RunsOnCard({ host }: { host: number }) {
  const virt = useHostVirt(host).data
  return (
    <>
      {virt?.machine && <MachineCard host={host} machine={virt.machine} />}
      {virt?.node && <NodeCard node={virt.node} />}
    </>
  )
}

const all = (
  <Link to="/virtualization?tab=machines" className="text-brand hover:underline">
    All machines
  </Link>
)

function MachineCard({ host, machine: m }: { host: number; machine: MachineOfHost }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [wrong, setWrong] = useState(false)
  const look = STATUS[m.status]
  return (
    <Card tight title="Runs on" actions={all}>
      <Facts
        rows={[
          [
            'Node',
            <span key="node">
              {m.node_host ? (
                <Link to={`/hosts/${m.node_host.id}`} className="text-brand hover:underline">
                  {m.node}
                </Link>
              ) : (
                <span className="font-medium">{m.node}</span>
              )}
              {m.since && (
                <>
                  , since <Time at={m.since} />
                </>
              )}
            </span>,
          ],
          [
            'Cluster',
            <Link key="cluster" to="/virtualization" className="text-brand hover:underline">
              {m.cluster.name}
            </Link>,
          ],
          ['Machine', `${KIND[m.kind]} ${m.vmid}`],
          ['State', m.gone_at ? <Chip key="state" kind="plain">✕ Deleted</Chip> : <Chip key="state" kind={look.chip}>{`${look.icon} ${look.word}`}</Chip>],
          ['Size', [m.cpus && `${m.cpus} CPUs`, m.memory_total && `${bytes(m.memory_total)} memory`, m.disk_total && `${bytes(m.disk_total)} disk`].filter(Boolean).join(', ')],
          ['If the node fails', m.ha ? 'It starts on another node' : 'It is down until the node is back'],
          [
            'Last backup',
            m.backup ? (
              <span className={m.backup.ok ? undefined : 'text-warn'}>
                {!m.backup.ok && '▲ Failed '}
                <Time at={m.backup.at} style="relative" />
              </span>
            ) : (
              m.covered === false && <span className="text-warn">▲ No backup job</span>
            ),
          ],
        ]}
      />
      {m.moves.length > 0 && (
        <>
          <h3 className="mb-1 mt-4 text-sm text-muted">Moves</h3>
          <ScrollBox label="Moves">
            <ul className="space-y-1.5 text-sm">
              {m.moves.map((v) => (
                <li key={v.at} className="flex flex-wrap justify-between gap-x-3">
                  <span>
                    {v.from} <span aria-hidden>→</span>
                    <span className="sr-only">to</span> {v.to}
                  </span>
                  <span className="text-muted">
                    <Time at={v.at} />
                  </span>
                </li>
              ))}
            </ul>
          </ScrollBox>
        </>
      )}
      {mayEdit && (
        <button type="button" className="mt-3 text-sm text-brand hover:underline" onClick={() => setWrong(true)}>
          Not this machine?
        </button>
      )}
      {wrong && <WrongDialog host={host} machine={m} onClose={() => setWrong(false)} />}
    </Card>
  )
}

/** It was taken for another machine. */
function WrongDialog({ host, machine: m, onClose }: { host: number; machine: MachineOfHost; onClose: () => void }) {
  const decide = useDecide('machines', m.id, onClose)
  return (
    <Modal
      open
      onClose={onClose}
      size="sm"
      title={`Is this host not ${m.name}?`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={decide.isPending} onClick={() => decide.mutate({ host_id: host, same: false })}>
            It is another one
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>
          The host loses the checks that came from {KIND[m.kind]} {m.vmid}, and keeps all others. {m.name} goes back to the machines that are not in Sentinel.
        </p>
        <FormError error={decide.error} />
      </div>
    </Modal>
  )
}

function NodeCard({ node }: { node: NodeOfHost }) {
  const list = (title: string, ha: boolean) => {
    const these = node.machines.filter((m) => m.ha === ha && m.status === 'running')
    if (these.length === 0) return null
    return (
      <div>
        <h3 className="mb-1 text-sm text-muted">{title}</h3>
        <ScrollBox label={title}>
          <ul className="space-y-1.5 text-sm">
            {these.map((m) => (
              <li key={m.id}>
                {m.host ? (
                  <Link to={`/hosts/${m.host.id}`} className="text-brand hover:underline">
                    {m.host.name}
                  </Link>
                ) : (
                  <>
                    {m.name} <span className="text-muted">not in Sentinel</span>
                  </>
                )}
              </li>
            ))}
          </ul>
        </ScrollBox>
      </div>
    )
  }
  const off = node.machines.filter((m) => m.status !== 'running').length
  return (
    <Card tight title="What runs on this node" actions={all}>
      <div className="grid gap-3">
        {list('Down if this node goes down', false)}
        {list('Starts on another node', true)}
        {off > 0 && <p className="text-sm text-muted">{off} more, not running</p>}
        {node.machines.length === 0 && <p className="text-sm text-muted">Nothing</p>}
      </div>
    </Card>
  )
}
