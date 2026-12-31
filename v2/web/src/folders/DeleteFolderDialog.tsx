import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate } from 'react-router'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import type { Folder } from '../inventory/queries'
import { Button, Modal, useToast } from '../ui'
import { CHANGE_IT, alsoGoes, type Deletion } from './deletion'

/** Deletes a folder or site with the empty folders inside it, after saying
 * what goes with it, or what has to change first. */
export function DeleteFolderDialog({ folder, onClose }: { folder: Folder; onClose: () => void }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const plan = useQuery({
    queryKey: ['folder', folder.id, 'deletion'],
    queryFn: ({ signal }) => api<Deletion>('GET', `/folders/${folder.id}/deletion`, undefined, signal),
    // What it says has to be true now.
    gcTime: 0,
    staleTime: 0,
  })
  const inside = plan.data?.folders ?? []
  const what = folder.site ? 'site' : 'folder'
  const count = inside.length === 1 ? '1 folder' : `${inside.length} folders`
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/folders/${folder.id}${inside.length > 0 ? `?with=${inside.map((f) => f.id).join(',')}` : ''}`),
    onSuccess: async () => {
      onClose()
      await navigate(folder.parent_id === null ? '?' : `?folder=${folder.parent_id}`)
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: inside.length > 0 ? `${folder.name} and ${count} were deleted` : `${folder.name} was deleted` })
    },
    // Something changed meanwhile: show how it is now.
    onError: () => plan.refetch(),
  })
  const blocked = (plan.data?.in_the_way.length ?? 0) > 0
  return (
    <Modal
      open
      onClose={onClose}
      title={blocked ? `${folder.name} cannot be deleted yet` : `Delete ${folder.name}?`}
      footer={
        <>
          <Button onClick={onClose}>{blocked ? 'Close' : 'Cancel'}</Button>
          {!blocked && (
            <Button variant="danger" busy={remove.isPending} disabled={!plan.data} onClick={() => remove.mutate()}>
              Delete {what}
              {inside.length > 0 && ` and ${count}`}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 text-sm">
        {plan.isPending ? (
          <div className="h-24 animate-pulse rounded bg-raised" />
        ) : plan.data && blocked ? (
          <ul className="divide-y divide-line/60">
            {plan.data.in_the_way.map((w) => (
              <li key={w.text} className="flex items-center gap-4 py-2.5 first:pt-0 last:pb-0">
                <span className="min-w-0 flex-1 break-words">{w.text}</span>
                <Link to={CHANGE_IT[w.what].to(folder.id, w.folder_id)} className="shrink-0 text-brand hover:underline">
                  {CHANGE_IT[w.what].open}
                </Link>
              </li>
            ))}
          </ul>
        ) : plan.data ? (
          <>
            {inside.length > 0 && (
              <>
                <p>{inside.length === 1 ? 'The folder inside it goes too:' : `The ${count} inside it go too:`}</p>
                <ul aria-label="Folders inside" className="max-h-56 space-y-1 overflow-y-auto rounded-md border border-line bg-bg px-3 py-2">
                  {inside.map((f) => (
                    <li key={f.id} className="break-words">
                      {f.path.join(' / ')}
                    </li>
                  ))}
                </ul>
              </>
            )}
            {alsoGoes(plan.data).map((line) => (
              <p key={line} className="break-words">
                {line}
              </p>
            ))}
            <p className="text-muted">No hosts are inside. Settings, tags and notes set here are deleted as well.</p>
          </>
        ) : null}
        <FormError error={plan.error ?? remove.error} />
      </div>
    </Modal>
  )
}
