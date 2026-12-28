import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Modal, TextInput } from '../ui'
import type { GraphContent, SavedGraph } from './graphs'

interface SaveDialogProps {
  content: GraphContent
  /** Rename or share this one; else it becomes a new graph. */
  graph?: SavedGraph
  onSaved: (graph: SavedGraph) => void
  onClose: () => void
}

export function SaveDialog({ content, graph, onSaved, onClose }: SaveDialogProps) {
  const client = useQueryClient()
  const mayShare = can(useMe(), 'inventory.edit')
  const [name, setName] = useState(graph?.name ?? '')
  const [shared, setShared] = useState(graph?.shared ?? false)
  const save = useMutation({
    mutationFn: () => api<SavedGraph>(graph ? 'PUT' : 'POST', graph ? `/graphs/${graph.id}` : '/graphs', { name, shared, content }),
    onSuccess: async (g) => {
      await client.invalidateQueries({ queryKey: ['graphs', 'saved'] })
      onSaved(g)
    },
  })
  return (
    <Modal open onClose={onClose} title={graph ? 'Rename or share' : 'Save graph'} size="sm">
      <form
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={100} autoFocus value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
        {mayShare && <Checkbox label="Share with everyone" help="People see only the values of hosts they may see." checked={shared} onChange={(e) => setShared(e.target.checked)} />}
        <FormError error={save.error} shown={['name']} />
        <div className="flex justify-end gap-2">
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={save.isPending}>
            Save
          </Button>
        </div>
      </form>
    </Modal>
  )
}
