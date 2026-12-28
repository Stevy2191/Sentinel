import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Time } from '../time/Time'
import { Button, Modal } from '../ui'
import { BACKUPS_KEY, type Backup } from './backups'

/** Asks once more, then restores. It closes when the restore has begun: the
 * page shows how it goes, and the sign-in page when it is done. */
export function RestoreDialog({ backup, onClose }: { backup: Backup; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const restore = useMutation({
    mutationFn: () => guard(() => api('POST', `/backups/${backup.name}/restore`)),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: BACKUPS_KEY })
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Restore this backup?"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={restore.isPending} onClick={() => restore.mutate()}>
            Restore
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        {backup.about && (
          <p>
            Sentinel goes back to how it was on <Time at={backup.about.made_at} style="full" />. Everything since then is gone from it.
          </p>
        )}
        {backup.about?.contents === 'settings' && <p>This one holds only settings: no problems and no measurements.</p>}
        <p>Everybody has to sign in again. The database from now is kept for a week, in case you want to go back.</p>
        <FormError error={restore.error} />
      </div>
    </Modal>
  )
}
