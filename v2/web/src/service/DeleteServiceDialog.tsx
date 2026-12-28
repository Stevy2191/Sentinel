import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Button, Modal, useToast } from '../ui'

interface DeleteServiceDialogProps {
  service: { id: number; name: string }
  /** The host's name. */
  host: string
  onClose: () => void
  /** Leaves a page that is about the service. */
  onDeleted?: () => void | Promise<void>
}

/** Deleting a service takes its graphs along. */
export function DeleteServiceDialog({ service, host, onClose, onDeleted }: DeleteServiceDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/services/${service.id}`),
    onSuccess: async () => {
      onClose()
      await onDeleted?.()
      client.removeQueries({ queryKey: ['service', service.id] })
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: `${service.name} was deleted` })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Delete ${service.name} on ${host}?`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
            Delete service
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>Its graphs and state changes go with it. Its past problems stay in the host’s history. It cannot be undone.</p>
        <FormError error={remove.error} />
      </div>
    </Modal>
  )
}
