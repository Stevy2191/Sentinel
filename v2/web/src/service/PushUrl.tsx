import { Button, useToast } from '../ui'
import { copyText } from '../ui/copy'
import { pushUrl } from './service'

/** A push check's address, shown this once. */
export function PushUrl({ path }: { path: string }) {
  const toast = useToast()
  const url = pushUrl(path)
  return (
    <div className="space-y-3 text-sm">
      <p>Have the job call this address when it is done:</p>
      <div className="flex items-center gap-2">
        <code className="min-w-0 flex-1 select-all break-all rounded-md border border-line bg-bg px-3 py-2 text-xs">{url}</code>
        <Button
          onClick={() =>
            void copyText(url).then((done) => toast.push(done ? { kind: 'success', title: 'Address copied' } : { kind: 'error', title: 'Could not copy', detail: 'Select the address and copy it.' }))
          }
        >
          Copy
        </Button>
      </div>
      <p className="text-muted">Keep it now: it is not shown again. Whoever has it can report for this job, so treat it like a password. If you lose it, make a new one on the service’s page.</p>
    </div>
  )
}
