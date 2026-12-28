import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { useToast } from '../ui'
import { Uninstall } from './Uninstall'

interface RemoveAgentDialogProps {
  agent: number
  /** Of its host. */
  name: string
  os: string
  osName: string
  onClose: () => void
}

/** Takes the agent off a host, which stays with its history. */
export function RemoveAgentDialog({ agent, name, os, osName, onClose }: RemoveAgentDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const remove = useMutation({
    mutationFn: () => guard(() => api('POST', `/agents/${agent}/revoke`)),
    onSuccess: async () => {
      onClose()
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: `The agent of ${name} was removed`, detail: 'The host and its history stay.' })
    },
  })
  return (
    <Confirm title={`Remove the agent of ${name}?`} action="Remove the agent" size="md" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
      <p>The checks that come from the agent are deleted, and Sentinel refuses what it sends. The host, its history and its other checks stay. If only the agent said whether the host is up, Sentinel pings it from now on, when it answers.</p>
      <Uninstall os={os} osName={osName}>
        Uninstall it on the server too:
      </Uninstall>
    </Confirm>
  )
}
