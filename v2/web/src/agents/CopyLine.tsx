import { copyText } from '../ui/copy'
import { Button, useToast } from '../ui'

/** A command to be run somewhere else. */
export function CopyLine({ text, main }: { text: string; main?: boolean }) {
  const toast = useToast()
  return (
    <div className="flex flex-wrap items-center gap-2">
      <code className="min-w-0 flex-1 basis-64 select-all break-all rounded-md border border-line bg-bg px-3 py-2 text-xs">{text}</code>
      <Button
        variant={main ? 'primary' : 'secondary'}
        onClick={() => void copyText(text).then((done) => toast.push(done ? { kind: 'success', title: 'Command copied' } : { kind: 'error', title: 'Could not copy', detail: 'Select the command and copy it.' }))}
      >
        Copy
      </Button>
    </div>
  )
}
