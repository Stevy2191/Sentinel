import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { AddSeveralDialog } from '../add/AddSeveralDialog'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Button, Modal, useToast } from '../ui'
import { AroundTable } from './AroundTable'
import { NO_CHOICE, candidates, connections, putBehind, toSend, type Around } from './around'
import type { Host } from './host'

/** What a device is reached through and what is behind it, from its
 * neighbors. */
export function AroundDialog({ host, around, onClose }: { host: Host; around: Around; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  // As it was when it was opened: a new reading must not move the lines.
  const [near] = useState(around.near)
  const [choice, setChoice] = useState({ ...NO_CHOICE, first: around.first })
  const [adding, setAdding] = useState(false)
  const { body, count } = toSend(near, choice)
  const more = candidates(near, choice)
  const save = useMutation({
    mutationFn: () => api('PUT', `/hosts/${host.id}/around`, body),
    onSuccess: async () => {
      await client.invalidateQueries()
      if (more.length > 0) setAdding(true)
      else onClose()
    },
  })
  if (adding)
    return (
      <AddSeveralDialog
        candidates={more}
        folder={host.folder_id}
        onAdded={(added) => putBehind(host.id, near, choice, added).catch((e: Error) => toast.push({ kind: 'error', title: 'They were added, but not put behind it', detail: e.message }))}
        onClose={onClose}
      />
    )
  return (
    <Modal
      open
      onClose={onClose}
      size="xl"
      title={`How is ${host.name} connected?`}
      description="Pick the one it is reached through. Everything else on it is then behind it."
      footer={
        <>
          <Button onClick={onClose}>Not now</Button>
          <Button variant="primary" busy={save.isPending} disabled={body.near.length === 0 && more.length === 0 && choice.first === around.first} onClick={() => save.mutate()}>
            {count > 0 ? `Save ${connections(count)}` : 'Save'}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <AroundTable near={near} choice={choice} onChange={setChoice} />
        <p className="text-xs text-muted">When a device goes down, you hear about that one, not about everything behind it. If a cable moves, Sentinel moves the connection too.</p>
        <FormError error={save.error} />
      </div>
    </Modal>
  )
}
