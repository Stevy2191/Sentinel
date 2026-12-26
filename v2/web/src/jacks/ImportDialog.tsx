import { useRef, useState } from 'react'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { csvTable } from '../graphs/csv'
import { save as saveFile } from '../graphs/export'
import { Button, Checkbox, Modal, Table, type Column } from '../ui'
import { useToast } from '../ui/toast-context'
import { jackText, useImportJacks, useReadJacks, type ReadJack } from './jacks'

const TEMPLATE = csvTable([
  ['Switch', 'Port', 'Room', 'Jack'],
  ['core-sw-01', '0/9', 'Room 118', '1A-09'],
])

const LINES: Column<ReadJack>[] = [
  { key: 'line', header: 'Line', align: 'right', render: (l) => l.line },
  { key: 'switch', header: 'Switch', render: (l) => <span className="whitespace-nowrap">{l.switch || '—'}</span> },
  { key: 'port', header: 'Port', render: (l) => l.port || '—' },
  { key: 'jack', header: 'Room and jack', render: (l) => jackText(l) },
  {
    key: 'what',
    header: 'What happens',
    render: (l) => (l.error ? <span className="text-warn">▲ {l.error} Left out.</span> : l.was ? `Changes. It was ${jackText(l.was)}.` : 'New'),
  },
]

const count = (n: number, one: string, many: string) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`

/** A list of wall jacks: first read, and saved once a person has seen what it
 * does. */
export function ImportDialog({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState('')
  const [complete, setComplete] = useState(false)
  const file = useRef<HTMLInputElement>(null)
  const read = useReadJacks()
  const save = useImportJacks()
  const toast = useToast()
  const found = read.data
  const does = found ? found.new + found.changed + (complete ? found.missing : 0) : 0
  const upload = async (f: File | undefined) => {
    if (f) setText(await f.text())
  }
  const start = () =>
    save.mutate(
      { text, complete },
      {
        onSuccess: (done) => {
          toast.push({ kind: 'success', title: `${count(done.new + done.changed, 'wall jack', 'wall jacks')} saved`, detail: done.forgotten > 0 ? `${done.forgotten} not in the list deleted.` : undefined })
          onClose()
        },
      },
    )
  return (
    <Modal
      open
      onClose={onClose}
      size="xl"
      title="Import wall jacks"
      description={found ? undefined : 'A table with the columns switch, port, room and jack. A CSV file, or copied from a spreadsheet.'}
      footer={
        <>
          {found && (
            <Button className="mr-auto" onClick={() => read.reset()}>
              Back
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          {found ? (
            <Button variant="primary" busy={save.isPending} disabled={does === 0} onClick={start}>
              {does === 0 ? 'Nothing to save' : `Save ${count(does, 'change', 'changes')}`}
            </Button>
          ) : (
            <Button variant="primary" busy={read.isPending} disabled={!text.trim()} onClick={() => read.mutate({ text, complete: false })}>
              Next
            </Button>
          )}
        </>
      }
    >
      {found ? (
        <div className="space-y-4">
          <p className="text-sm">
            {[`${count(found.new, 'jack is', 'jacks are')} new`, `${count(found.changed, 'changes', 'change')}`, `${count(found.same, 'stays', 'stay')} as before`].join(', ')}.
            {found.wrong > 0 && <span className="text-warn"> ▲ {count(found.wrong, 'line cannot', 'lines cannot')} be used.</span>}
          </p>
          {found.missing > 0 && <Checkbox label={`Delete the ${count(found.missing, 'jack', 'jacks')} of these switches that the list does not have`} checked={complete} onChange={(e) => setComplete(e.target.checked)} />}
          {found.lines.length > 0 && (
            <div className="h-80">
              <Table label="Lines" columns={LINES} rows={found.lines} rowKey={(l) => String(l.line)} />
            </div>
          )}
          <FormError error={save.error} />
        </div>
      ) : (
        <div
          className="space-y-3"
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            const [f] = e.dataTransfer.files
            if (!f) return
            e.preventDefault()
            void upload(f)
          }}
        >
          <textarea
            aria-label="Your list"
            rows={12}
            spellCheck={false}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={'switch,port,room,jack\ncore-sw-01,0/9,Room 118,1A-09'}
            className="w-full resize-none rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70"
          />
          {fieldError(read.error, 'text') && (
            <p role="alert" className="text-sm text-crit">
              {fieldError(read.error, 'text')}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <input ref={file} type="file" accept=".csv,.txt,text/csv,text/plain" className="hidden" aria-label="CSV file" onChange={(e) => void upload(e.target.files?.[0]).then(() => file.current && (file.current.value = ''))} />
            <Button size="sm" onClick={() => file.current?.click()}>
              Choose a CSV file
            </Button>
            <Button size="sm" onClick={() => saveFile('wall-jacks-template.csv', new Blob([TEMPLATE], { type: 'text/csv;charset=utf-8' }))}>
              Download template
            </Button>
          </div>
          <FormError error={read.error} shown={['text']} />
        </div>
      )}
    </Modal>
  )
}
