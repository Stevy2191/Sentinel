import { useEffect, useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { FormError } from '../feedback/FormError'
import { Button, Modal } from '../ui'
import { BACKUPS_KEY, upload, type Backup } from './backups'

/** Takes a backup file from this computer, then goes on to restoring it. */
export function UploadDialog({ onClose, onRestore }: { onClose: () => void; onRestore: (b: Backup) => void }) {
  const client = useQueryClient()
  const [file, setFile] = useState<File | null>(null)
  const [share, setShare] = useState(0)
  const stop = useRef<AbortController | null>(null)
  useEffect(() => () => stop.current?.abort(), [])
  const send = useMutation({
    mutationFn: (f: File) => {
      setShare(0)
      stop.current = new AbortController()
      return upload(f, setShare, stop.current.signal)
    },
    onSuccess: async (b) => {
      await client.invalidateQueries({ queryKey: BACKUPS_KEY })
      if (b.about?.fit === 'ready') onRestore(b)
    },
  })
  const fit = send.data?.about?.fit
  return (
    <Modal
      open
      onClose={onClose}
      title="Upload a backup"
      footer={
        <>
          <Button onClick={onClose}>{fit ? 'Close' : 'Cancel'}</Button>
          {!fit && (
            <Button variant="primary" disabled={!file} busy={send.isPending} onClick={() => file && send.mutate(file)}>
              Upload
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4 text-sm">
        {!fit && (
          <input
            type="file"
            aria-label="Backup file"
            accept=".backup"
            disabled={send.isPending}
            onChange={(e) => {
              setFile(e.target.files?.[0] ?? null)
              send.reset()
            }}
            className="block w-full file:mr-3 file:h-9 file:cursor-pointer file:rounded-md file:border file:border-line file:bg-raised file:px-3 file:text-sm file:text-fg"
          />
        )}
        {send.isPending && <progress aria-label="Uploaded" value={share} className="h-2 w-full accent-brand" />}
        {fit === 'other_key' && (
          <p>
            It is uploaded, but was made with another backup key. Restore it with the command, which asks for the key:{' '}
            <Link to="/help/restore" className="text-brand hover:underline">
              how to
            </Link>
          </p>
        )}
        {fit === 'newer' && <p>It is uploaded, but was made by a newer Sentinel. Update this server first.</p>}
        <FormError error={send.error} />
      </div>
    </Modal>
  )
}
