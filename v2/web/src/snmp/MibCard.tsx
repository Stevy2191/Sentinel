import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { cx } from '../ui'
import { MibFilesDialog } from './MibFilesDialog'
import { StepCard } from './StepCard'
import { contents, encoded, type MibAdded, type MibFile } from './mibs'

const MAX_BYTES = 32 * 1024 * 1024

function Result({ added }: { added: MibAdded }) {
  if (added.result === 'refused') {
    return (
      <li className="[overflow-wrap:anywhere]">
        <span className="text-crit">✕ {added.file}:</span> {added.message}
      </li>
    )
  }
  const bad = added.problems.filter((p) => p.serious).length
  return added.modules.map((m) => (
    <li key={m.name} className="[overflow-wrap:anywhere]">
      <span className="text-ok">✓</span> <strong>{m.name}</strong> {added.result === 'shipped' ? 'came with Sentinel.' : `read: ${contents(m)}.`}
      {m.missing.length > 0 && <span className="text-warn"> It needs {m.missing.join(', ')}. Add {m.missing.length === 1 ? 'that file' : 'those files'} too.</span>}
      {bad > 0 && <span className="text-warn"> {bad === 1 ? '1 part' : `${bad} parts`} could not be read.</span>}
    </li>
  ))
}

/** Step 1: the files that say what a device's numbers are. */
export function MibCard({ files, onAdded }: { files: MibFile[]; onAdded: (module: string) => void }) {
  const client = useQueryClient()
  const input = useRef<HTMLInputElement>(null)
  const [over, setOver] = useState(false)
  const [managing, setManaging] = useState(false)
  const add = useMutation({
    mutationFn: async (chosen: File[]) => {
      if (chosen.reduce((n, f) => n + f.size, 0) > MAX_BYTES) throw new Error('These are more than 32 MB. Add fewer at once.')
      return api<MibAdded[]>('POST', '/mibs', { files: await Promise.all(chosen.map(encoded)) })
    },
    onSuccess: async (done) => {
      // A first reading that is still on its way does not have them.
      await client.cancelQueries({ queryKey: ['mibs'] })
      await client.invalidateQueries({ queryKey: ['mibs'] })
      const first = done.flatMap((d) => d.modules).find((m) => m.values > 0)
      if (first) onAdded(first.name)
    },
  })
  const take = (list: FileList | null) => {
    if (list?.length && !add.isPending) add.mutate(Array.from(list))
  }
  return (
    <StepCard step={1} title="Add the vendor’s MIB" actions={files.length > 0 && <button type="button" className="text-brand hover:underline" onClick={() => setManaging(true)}>{files.length === 1 ? '1 file' : `${files.length} files`}</button>}>
      <div
        onDragOver={(e) => {
          e.preventDefault()
          setOver(true)
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          e.preventDefault()
          setOver(false)
          take(e.dataTransfer.files)
        }}
        className={cx('rounded-lg border border-dashed px-3 py-4 text-center text-muted', over ? 'border-brand bg-brand/10' : 'border-line')}
      >
        {add.isPending ? (
          'Reading…'
        ) : (
          <>
            Drop .mib, .my, .txt or .zip files here, or{' '}
            <button type="button" className="text-brand hover:underline" onClick={() => input.current?.click()}>
              browse
            </button>
          </>
        )}
        <input
          ref={input}
          type="file"
          multiple
          hidden
          aria-label="MIB files"
          onChange={(e) => {
            take(e.target.files)
            // The same file can be chosen again after a change.
            e.target.value = ''
          }}
        />
      </div>
      <FormError error={add.error} />
      {add.data && (
        <div role="status" className="max-h-24 overflow-y-auto">
          <ul aria-label="What was read" className="space-y-1">
            {add.data.map((a, i) => (
              <Result key={`${i} ${a.file}`} added={a} />
            ))}
          </ul>
        </div>
      )}
      {managing && <MibFilesDialog files={files} onClose={() => setManaging(false)} />}
    </StepCard>
  )
}
