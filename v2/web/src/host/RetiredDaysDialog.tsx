import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'

const KEY = 'hosts.retired_after_days'

/** After how many days down a host is offered for removal. */
export function RetiredDaysDialog({ days, onClose }: { days: number; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [value, setValue] = useState(String(days))
  const save = useMutation({
    mutationFn: () => guard(() => api('PUT', '/settings', { changes: { [KEY]: Number(value) } })),
    onSuccess: async () => {
      await Promise.all([client.invalidateQueries({ queryKey: ['hosts', 'retired'] }), client.invalidateQueries({ queryKey: ['settings'] })])
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Retired hosts"
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="retired-days" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="retired-days"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Days down" type="number" min={7} max={3650} required value={value} onChange={(e) => setValue(e.target.value)} help="A host that is down this long is listed. It is never removed without a person." error={fieldError(save.error, KEY)} />
        <FormError error={save.error} shown={[KEY]} />
      </form>
    </Modal>
  )
}
