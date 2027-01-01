import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'

/** A person says whether a node or a machine is a host. */
export function useDecide(what: 'machines' | 'nodes', id: number, onDone: () => void) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (say: { host_id: number; same: boolean }) => api('POST', `/virtualization/${what}/${id}/same`, say),
    onSuccess: async () => {
      await client.invalidateQueries()
      onDone()
    },
  })
}
