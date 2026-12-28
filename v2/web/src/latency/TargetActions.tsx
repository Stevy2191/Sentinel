import { useState } from 'react'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { DeleteServiceDialog } from '../service/DeleteServiceDialog'
import { useService } from '../service/service'
import { ServiceDialog } from '../service/ServiceDialog'
import { Button, Modal } from '../ui'
import type { LatencyTarget } from './latency'

interface TargetActionsProps {
  target: Pick<LatencyTarget, 'id' | 'name' | 'host' | 'host_id'>
  /** In a row of a list. */
  small?: boolean
  onDeleted?: () => void
}

/** Change and Delete, for those who may. */
export function TargetActions({ target, small, onDeleted }: TargetActionsProps) {
  const me = useMe()
  const [open, setOpen] = useState<'change' | 'delete' | null>(null)
  const service = useService(target.id, open === 'change')
  if (!can(me, 'inventory.edit')) return null
  const close = () => setOpen(null)
  const button = (what: 'change' | 'delete', word: string) => (
    <Button size={small ? 'sm' : undefined} variant={small ? 'ghost' : undefined} aria-label={small ? `${word} ${target.name}` : undefined} busy={what === 'change' && open === what && service.isPending} onClick={() => setOpen(what)}>
      {word}
    </Button>
  )
  return (
    <span className="flex gap-1">
      {button('change', 'Change')}
      {button('delete', 'Delete')}
      {open === 'change' && !service.data && service.isError && (
        <Modal open onClose={close} title={target.name}>
          <ErrorState error={service.error} what="the target" onRetry={() => void service.refetch()} />
        </Modal>
      )}
      {open === 'change' && service.data && <ServiceDialog host={target.host_id} service={service.data} onClose={close} />}
      {open === 'delete' && <DeleteServiceDialog service={target} host={target.host} onClose={close} onDeleted={onDeleted} />}
    </span>
  )
}
