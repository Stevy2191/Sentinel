import { useRef, useState, type ReactNode } from 'react'
import { Button, Card } from '../ui'
import { count, MAX_BYTES, type ImportFile } from './plan'

interface FileChooserProps {
  title: string
  /** Which file to choose. */
  hint: ReactNode
  tooLarge: string
  files?: ImportFile[]
  onFiles: (files: ImportFile[]) => void
  /** Leaves out what the server does not need. */
  slim?: (text: string) => string
}

/** Text files, read here in the browser. */
export function FileChooser({ title, hint, tooLarge, files, onFiles, slim }: FileChooserProps) {
  const input = useRef<HTMLInputElement>(null)
  const [error, setError] = useState<string | null>(null)
  const choose = async (list: FileList | null) => {
    if (!list || list.length === 0) return
    const chosen = Array.from(list)
    if (!slim && chosen.reduce((n, f) => n + f.size, 0) > MAX_BYTES) {
      setError(tooLarge)
      return
    }
    try {
      const read: ImportFile[] = []
      // One after another: logs can be large.
      for (const f of chosen) {
        const text = await f.text()
        read.push({ name: f.name, text: slim ? slim(text) : text })
      }
      if (read.reduce((n, f) => n + f.text.length, 0) > MAX_BYTES) {
        setError(tooLarge)
        return
      }
      setError(null)
      onFiles(read)
    } catch {
      setError('A file could not be read. Choose the files again.')
    }
  }
  return (
    <Card title={title}>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
        <Button variant={files ? 'secondary' : 'primary'} onClick={() => input.current?.click()}>
          {files ? 'Choose other files' : 'Choose files'}
        </Button>
        <input
          ref={input}
          type="file"
          multiple
          hidden
          aria-label="Files"
          onChange={(e) => {
            void choose(e.target.files).finally(() => {
              // The same file can be chosen again after a change.
              if (input.current) input.current.value = ''
            })
          }}
        />
        <p className="min-w-0 break-words text-muted">{!files ? hint : files.length > 4 ? count(files.length, 'file') : files.map((f) => f.name).join(', ')}</p>
      </div>
      {error && (
        <p role="alert" className="mt-3 text-sm text-crit">
          {error}
        </p>
      )}
    </Card>
  )
}
