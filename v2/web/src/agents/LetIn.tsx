import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { Button, useToast } from '../ui'
import { ApproveDialog } from './ApproveDialog'
import { looksLike, type Agent } from './agents'

/** The answers for an agent that waits. When it looks like a host that is
 * there, one click says that it is that one. */
export function LetIn({ agent }: { agent: Agent }) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const [open, setOpen] = useState<'any' | 'new'>()
  const name = agent.hostname || 'this server'
  const host = looksLike(agent)
  const same = useMutation({
    mutationFn: (id: number) => guard(() => api('POST', `/agents/${agent.id}/approve`, { host_id: id })),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: `${name} joined ${host?.name}`, detail: 'It reports within a minute.' })
      await client.invalidateQueries()
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not approve it', detail: e.message }),
  })
  return (
    <>
      {host ? (
        <>
          <Button size="sm" variant="primary" busy={same.isPending} aria-label={`${name} is the same server as ${host.name}`} onClick={() => same.mutate(host.id)}>
            Same server
          </Button>
          <Button size="sm" aria-label={`${name} is a new server`} onClick={() => setOpen('new')}>
            New server…
          </Button>
        </>
      ) : (
        <Button size="sm" aria-label={`Approve ${name}`} onClick={() => setOpen(agent.reason === 'copy' ? 'new' : 'any')}>
          Approve…
        </Button>
      )}
      {open && <ApproveDialog agent={agent} asNew={open === 'new'} onClose={() => setOpen(undefined)} />}
    </>
  )
}
