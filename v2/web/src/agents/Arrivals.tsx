import { useState } from 'react'
import { Link } from 'react-router'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'
import { ApproveDialog } from './ApproveDialog'
import { reasonOf, type Agent } from './agents'

/** The servers that came with the command on this page. */
export function Arrivals({ agents, several }: { agents: Agent[]; several: boolean }) {
  const [approving, setApproving] = useState<Agent>()
  if (agents.length === 0) {
    return (
      <Card title="Waiting for the server">
        <p role="status" className="text-sm text-muted">
          Run the command on {several ? 'each server. They show' : 'the server. It shows'} up here within seconds. You can leave this page: {several ? 'they are' : 'it is'} added either way.
        </p>
      </Card>
    )
  }
  return (
    <Card title={several ? `${agents.length.toLocaleString('en-US')} arrived` : 'It arrived'} detail={several ? 'The checks that fit each server start by themselves.' : undefined}>
      <ul aria-label="Arrived" role="status" className="max-h-96 space-y-3 overflow-y-auto text-sm">
        {agents.map((a) => (
          <li key={a.id} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            {a.host ? <Chip kind="ok">✓ Arrived</Chip> : <Chip kind="warn">! {reasonOf(a.reason).short}</Chip>}
            {a.host ? (
              <Link to={`/hosts/${a.host.id}`} className="font-medium text-brand hover:underline">
                {a.host.name}
              </Link>
            ) : (
              <strong className="font-semibold">{a.hostname}</strong>
            )}
            <span className="text-muted">
              {[a.os_name, a.address && `from ${a.address}`].filter(Boolean).join(', ')}, <Time at={a.first_seen_at} style="relative" />
            </span>
            {a.state === 'waiting' && (
              <>
                <span className="basis-full sm:basis-auto">{reasonOf(a.reason).long}</span>
                <Button size="sm" onClick={() => setApproving(a)}>
                  Approve…
                </Button>
              </>
            )}
          </li>
        ))}
      </ul>
      {approving && <ApproveDialog agent={approving} onClose={() => setApproving(undefined)} />}
    </Card>
  )
}
