import { useId, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { useTimeZone } from '../time/useTimeZone'
import { fromZoned, toZoned } from '../time/zoned'
import { Button, Card, Modal, TextInput, useToast } from '../ui'
import { fromView, type Downtime, type Target } from './downtime'
import { Targets } from './Targets'

interface DowntimeFormProps {
  /** The one to change; a new one when left out. */
  of?: Downtime
  /** What a new one starts with. */
  targets?: Target[]
  onClose: () => void
  /** Beside the list rather than over the page. */
  card?: boolean
}

/** Plans a downtime, or changes one that is not over. */
export function DowntimeForm({ of, targets: given = [], onClose, card }: DowntimeFormProps) {
  const zone = useTimeZone()
  const client = useQueryClient()
  const toast = useToast()
  const id = useId()
  const begun = of?.state === 'active'
  const [reason, setReason] = useState(of?.reason ?? '')
  const [targets, setTargets] = useState<Target[]>(() => of?.targets.flatMap(fromView) ?? given)
  const [starts, setStarts] = useState(() => toZoned(of?.starts_at ?? new Date().toISOString(), zone))
  const [ends, setEnds] = useState(() => toZoned(of?.ends_at ?? new Date(Date.now() + 2 * 3_600_000).toISOString(), zone))
  const save = useMutation({
    mutationFn: () => {
      const body = {
        reason,
        targets: targets.map((t) => t.input),
        ends_at: fromZoned(ends, zone) ?? '',
        ...(!begun && { starts_at: fromZoned(starts, zone) ?? '' }),
      }
      return of ? api<Downtime>('PATCH', `/downtimes/${of.id}`, body) : api<Downtime>('POST', '/downtimes', body)
    },
    onSuccess: async (d) => {
      toast.push({ kind: 'success', title: of ? 'Downtime changed' : d.state === 'active' ? 'Downtime has begun' : 'Downtime planned' })
      await client.invalidateQueries()
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const title = of ? 'Change downtime' : 'Schedule downtime'
  const form = (
    <form
      id={id}
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <TextInput label="Reason" required maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} error={error('reason')} />
      <div>
        <Targets value={targets} onChange={setTargets} />
        {error('targets') && (
          <p role="alert" className="mt-1 text-sm text-crit">
            {error('targets')}
          </p>
        )}
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <TextInput label="Start" type="datetime-local" required disabled={begun} value={starts} onChange={(e) => setStarts(e.target.value)} error={error('starts_at')} />
        <TextInput label="End" type="datetime-local" required value={ends} onChange={(e) => setEnds(e.target.value)} help={`In ${zone} time.`} error={error('ends_at')} />
      </div>
      <FormError error={save.error} shown={['reason', 'targets', 'starts_at', 'ends_at']} />
    </form>
  )
  const buttons = (
    <>
      <Button onClick={onClose}>Cancel</Button>
      <Button variant="primary" type="submit" form={id} busy={save.isPending} disabled={targets.length === 0} title={targets.length === 0 ? 'Choose what it applies to' : undefined}>
        Save
      </Button>
    </>
  )
  if (!card)
    return (
      <Modal open onClose={onClose} title={title} footer={buttons}>
        {form}
      </Modal>
    )
  return (
    <Card title={title} className="max-h-full overflow-y-auto">
      {form}
      <div className="mt-5 flex justify-end gap-2">{buttons}</div>
    </Card>
  )
}
