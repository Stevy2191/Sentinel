import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { helpPath } from '../help/data'
import { bytes } from '../system/health'
import { Button, cx } from '../ui'
import { Chip } from '../ui/Chip'
import { ageText, foundText, type Found } from './files'

/** What the agent finds at a path right now, when somebody asks. */
export function FoundBox({ host, path }: { host: number; path: string }) {
  const look = useMutation({ mutationFn: (path: string) => api<Found>('POST', `/hosts/${host}/agent/look`, { path }) })
  const typed = path.trim()
  // What was found somewhere else says nothing about this path.
  const here = look.variables === typed
  const found = here ? look.data : undefined
  const error = here && look.error
  return (
    <section aria-label="What is there now" className={cx('flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl border bg-surface px-5 py-4 text-sm', found?.state === 'there' ? 'border-ok/50' : found || error ? 'border-warn/50' : 'border-line')}>
      <p role="status" className="min-w-0 flex-1 basis-72 break-words">
        {error ? (fieldError(error, 'path') ?? (error instanceof ApiError ? error.message : 'Sentinel does not answer.')) : found ? <What found={found} /> : look.isPending && here ? 'The agent looks…' : 'See what is there before you save.'}
      </p>
      <Button busy={look.isPending} disabled={!typed} onClick={() => look.mutate(typed)}>
        {found ? 'Look again' : 'Look now'}
      </Button>
    </section>
  )
}

function What({ found }: { found: Found }) {
  switch (found.state) {
    case 'there':
      return (
        <>
          <Chip kind="ok">✓ Found</Chip> <strong className="font-semibold">{foundText(found)}</strong>
          {found.newest && (
            <>
              , newest <span className="font-mono text-xs">{found.newest.name}</span>, {ageText(found.newest.age)} old, {bytes(found.newest.bytes)}
            </>
          )}
          {found.files > 1 && `. All together ${bytes(found.bytes)}.`}
        </>
      )
    case 'missing':
      return 'Nothing is there. You can still add the check: it is a problem until something is.'
    case 'no_access':
      return (
        <>
          The agent may not look there.{' '}
          <Link to={helpPath('files-and-folders')} className="text-brand hover:underline">
            How to let it
          </Link>
        </>
      )
    default:
      return 'The disk or share gives no answer.'
  }
}
