import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { CopyLine } from '../agents/CopyLine'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { Button } from '../ui'
import { ABOUT, SET_UP } from './about'

/** Updates Sentinel after a question; where it cannot yet, how to change that. */
export function UpdateButton({ ready }: { ready: boolean }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [asking, setAsking] = useState(false)
  const start = useMutation({
    mutationFn: () => guard(() => api('POST', '/system/update')),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ABOUT })
      setAsking(false)
    },
  })
  if (!ready)
    return (
      <details className="mt-3 text-sm">
        <summary className="cursor-pointer text-brand">Update from this page</summary>
        <p className="mb-2 mt-2 text-muted">Run this once on Sentinel’s server. It adds a small service that can only update Sentinel; Sentinel itself gets no new rights.</p>
        <CopyLine text={SET_UP} />
      </details>
    )
  return (
    <>
      <Button variant="primary" className="mt-3" onClick={() => setAsking(true)}>
        Update Sentinel
      </Button>
      {asking && (
        <Confirm title="Update Sentinel?" action="Update" danger={false} busy={start.isPending} error={start.error} onConfirm={() => start.mutate()} onClose={() => setAsking(false)}>
          <p>Sentinel makes a backup first. Then it starts again with the new version, usually within a minute.</p>
          <p className="text-muted">Nothing is checked until it is back. Agents keep what they measure and send it afterward.</p>
        </Confirm>
      )}
    </>
  )
}
