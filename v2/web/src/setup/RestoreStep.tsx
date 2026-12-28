import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { sendParts, type Job } from '../backups/backups'
import { Restoring } from '../backups/Restoring'
import { FormError } from '../feedback/FormError'
import { Button, TextInput } from '../ui'

const PATH = '/setup/restore/uploads'

/** Instead of a new account: everything from a backup of another server. */
export function RestoreStep({ onBack }: { onBack: () => void }) {
  const [code, setCode] = useState('')
  const [key, setKey] = useState('')
  const [file, setFile] = useState<File | null>(null)
  const [share, setShare] = useState(0)
  // What is on the server already: another try does not send it again.
  const [sent, setSent] = useState<{ file: File; id: string } | null>(null)
  const [started, setStarted] = useState(false)
  const stop = useRef<AbortController | null>(null)
  useEffect(() => () => stop.current?.abort(), [])

  const restore = useMutation({
    mutationFn: async (f: File) => {
      stop.current = new AbortController()
      let id = sent?.file === f ? sent.id : null
      if (!id) {
        setShare(0)
        id = await sendParts(PATH, { code: code.trim() }, f, setShare, stop.current.signal)
        setSent({ file: f, id })
      }
      try {
        await api('POST', '/setup/restore', { upload: id, key }, stop.current.signal)
      } catch (e) {
        // Not a backup, or the server has started anew since.
        if (fieldError(e, 'file') || (e instanceof ApiError && e.status === 404)) setSent(null)
        throw e
      }
    },
    onSuccess: () => setStarted(true),
  })

  // The server forgets the upload when it starts anew, with the backup.
  const job = useQuery({
    queryKey: ['setup-restore', sent?.id],
    queryFn: async ({ signal }) => {
      try {
        return await api<Job | null>('GET', `${PATH}/${sent?.id}`, undefined, signal)
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) window.location.assign('/')
        throw e
      }
    },
    enabled: started && sent !== null,
    refetchInterval: 1_500,
    retry: false,
    gcTime: 0,
  })
  const failed = started && job.data?.running === false ? job.data.error : null
  if (started && !failed) return <Restoring />

  const submit = (e: FormEvent) => {
    e.preventDefault()
    setStarted(false)
    if (file) restore.mutate(file)
  }
  const wrong = (field: string) => fieldError(restore.error, field)
  return (
    <form onSubmit={submit} className="space-y-5">
      <h2 className="text-lg font-semibold">Restore a backup</h2>
      <TextInput
        label="Setup code"
        required
        autoFocus
        autoComplete="off"
        spellCheck={false}
        placeholder="K7QM-3XPA"
        className="font-mono uppercase placeholder:normal-case sm:w-56"
        value={code}
        onChange={(e) => setCode(e.target.value)}
        error={wrong('code')}
        help="It’s in the server’s log (look for setup_code), or run: sentinel-server setup-code"
      />
      <label className="block space-y-1.5 text-sm">
        <span className="font-medium">
          Backup file{' '}
          <span className="text-crit" aria-hidden>
            *
          </span>
        </span>
        <input
          type="file"
          required
          accept=".backup"
          disabled={restore.isPending}
          onChange={(e) => {
            setFile(e.target.files?.[0] ?? null)
            restore.reset()
          }}
          className="block w-full file:mr-3 file:h-9 file:cursor-pointer file:rounded-md file:border file:border-line file:bg-raised file:px-3 file:text-sm file:text-fg"
        />
        {wrong('file') && (
          <span role="alert" className="block text-crit">
            {wrong('file')}
          </span>
        )}
      </label>
      <TextInput
        label="Backup key"
        required
        autoComplete="off"
        spellCheck={false}
        className="font-mono"
        value={key}
        onChange={(e) => setKey(e.target.value)}
        error={wrong('key')}
        help="The one you saved from the old server."
      />
      {restore.isPending && <progress aria-label="Uploaded" value={share} className="h-2 w-full accent-brand" />}
      <FormError error={restore.error} shown={['code', 'file', 'key']} />
      {failed && !restore.isPending && (
        <p role="alert" className="rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">
          The restore failed, and nothing was changed. {failed}
        </p>
      )}
      <div className="flex items-center justify-between">
        <button type="button" onClick={onBack} disabled={restore.isPending} className="text-sm text-brand hover:underline">
          Set up a new Sentinel instead
        </button>
        <Button type="submit" variant="primary" busy={restore.isPending} disabled={!file || !key || !code}>
          Restore
        </Button>
      </div>
    </form>
  )
}
