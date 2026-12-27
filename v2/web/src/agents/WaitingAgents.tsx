import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'
import { ApproveDialog } from './ApproveDialog'
import { reasonOf, type Agent } from './agents'

/** Agents that nobody let in yet, and why. */
export function WaitingAgents({ agents, mayEdit }: { agents: Agent[]; mayEdit: boolean }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [approving, setApproving] = useState<Agent>()
  const [rejecting, setRejecting] = useState<Agent>()
  const reject = useMutation({
    mutationFn: (a: Agent) => guard(() => api('POST', `/agents/${a.id}/revoke`)),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['agents'] })
      setRejecting(undefined)
    },
  })
  return (
    <Card title="Waiting for approval" detail="Nothing they send is kept until you approve them." className="border-warn/60">
      <ul aria-label="Waiting for approval" className="max-h-72 divide-y divide-line overflow-y-auto text-sm">
        {agents.map((a) => {
          const why = reasonOf(a.reason)
          const name = a.hostname || 'A server without a name'
          return (
            <li key={a.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-3 first:pt-0 last:pb-0">
              <div className="min-w-0 flex-1 basis-64">
                <p className="break-words">
                  <strong className="font-semibold">{name}</strong> <span className="text-muted">{[a.os_name, a.address].filter(Boolean).join(', ')}, first seen <Time at={a.first_seen_at} style="relative" /></span>
                </p>
                <p className="mt-1 flex flex-wrap items-center gap-2">
                  <Chip kind="warn">{why.short}</Chip>
                  <span className="min-w-0">
                    {why.long}
                    {a.may_be && ` It may be ${a.may_be.host.name}.`}
                  </span>
                </p>
              </div>
              {mayEdit && (
                <div className="flex gap-2">
                  <Button size="sm" aria-label={`Approve ${name}`} onClick={() => setApproving(a)}>
                    Approve…
                  </Button>
                  <Button
                    size="sm"
                    aria-label={`Reject ${name}`}
                    onClick={() => {
                      reject.reset()
                      setRejecting(a)
                    }}
                  >
                    Reject…
                  </Button>
                </div>
              )}
            </li>
          )
        })}
      </ul>
      {approving && <ApproveDialog agent={approving} onClose={() => setApproving(undefined)} />}
      {rejecting && (
        <Confirm title={`Reject ${rejecting.hostname || 'this server'}?`} action="Reject" busy={reject.isPending} error={reject.error} onConfirm={() => reject.mutate(rejecting)} onClose={() => setRejecting(undefined)}>
          Sentinel refuses everything it sends. To let it in later, install the agent again with a new token.
        </Confirm>
      )}
    </Card>
  )
}
