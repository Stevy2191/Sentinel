import { useEffect, useState, type FormEvent } from 'react'
import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { portPath } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { FoundDetail } from '../find/FoundDetail'
import { FoundList, LineList } from '../find/FoundList'
import { jackText, type Jack } from '../jacks/jacks'
import { linesOf, MOST_LINES, useFind, useFindList, type Line } from '../find/find'
import { Button, Field, Modal, buttonClass, cx } from '../ui'

/** Where is it plugged in, and where was it before? */
export function FindDevice() {
  const [params, setParams] = useSearchParams()
  const q = params.get('q')?.trim() ?? ''
  const mac = params.get('mac')
  const [typed, setTyped] = useState(q)
  const [pasting, setPasting] = useState(false)
  const [lines, setLines] = useState<Line[] | null>(null)
  // Back, or a link to another search.
  useEffect(() => setTyped(q), [q])
  const find = (e: FormEvent) => {
    e.preventDefault()
    setLines(null)
    const next = typed.trim()
    if (next) setParams({ q: next })
    else setParams({})
  }
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader title="Find a device" />
      <form role="search" onSubmit={find} className="flex flex-wrap gap-2">
        <input
          type="search"
          autoFocus
          aria-label="Find"
          autoComplete="off"
          spellCheck={false}
          maxLength={200}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          placeholder="Name, address, MAC address or its last 4 characters, maker, serial number, room or wall jack"
          className="h-11 min-w-0 flex-1 basis-72 rounded-md border border-line bg-bg px-3 text-base text-fg placeholder:text-sm placeholder:text-muted/70"
        />
        <Button type="submit" variant="primary" className="h-11">
          Find
        </Button>
        <Button className="h-11" onClick={() => setPasting(true)}>
          Paste a list
        </Button>
        <Link to="/tools/find/jacks" className={cx(buttonClass(), 'h-11')}>
          Wall jacks
        </Link>
      </form>
      {lines && !q ? <LineList lines={lines} /> : q && <Results q={q} mac={mac} />}
      {pasting && (
        <PasteDialog
          onClose={() => setPasting(false)}
          onFound={(found) => {
            setPasting(false)
            setLines(found)
            setParams({})
          }}
        />
      )}
      {lines && q && mac && (
        <button type="button" onClick={() => setParams({})} className="self-start text-sm text-brand hover:underline">
          Back to your list
        </button>
      )}
    </div>
  )
}

function Results({ q, mac }: { q: string; mac: string | null }) {
  const found = useFind(q)
  const all = found.data?.devices
  const jacks = found.data?.jacks ?? []
  if (!all) return found.isError ? <ErrorState error={found.error} what="the devices" onRetry={() => void found.refetch()} /> : <Loading />
  const one = all.length === 1 ? all[0] : all.find((d) => d.mac !== null && d.mac === mac)
  if (one)
    return (
      <>
        <JacksFound jacks={jacks} />
        {all.length > 1 && (
          <Link to={`/tools/find?${new URLSearchParams({ q })}`} className="self-start text-sm text-brand hover:underline">
            All {all.length} that fit
          </Link>
        )}
        <FoundDetail key={one.mac ?? one.host?.id} found={one} back={`/tools/find?${new URLSearchParams({ q, ...(one.mac && { mac: one.mac }) })}`} />
      </>
    )
  if (all.length === 0 && jacks.length > 0)
    return (
      <>
        <JacksFound jacks={jacks} />
        <EmptyState title="Nothing is plugged in there now" />
      </>
    )
  if (all.length === 0) return <EmptyState title="Nothing found" joke="It may have been in your pocket all along.">No switch or router has seen it in the last 30 days, and no host in Sentinel is called that.</EmptyState>
  return (
    <>
      <JacksFound jacks={jacks} />
      <FoundList devices={all} more={found.data?.more ?? false} q={q} />
    </>
  )
}

/** The wall jacks that fit, with their ports; a few of them, as the devices
 * are what people look for. */
function JacksFound({ jacks }: { jacks: Jack[] }) {
  if (jacks.length === 0) return null
  return (
    <ul aria-label="Wall jacks that fit" className="flex flex-wrap gap-x-6 gap-y-1 text-sm">
      {jacks.slice(0, 5).map((j) => (
        <li key={j.port.id}>
          {jackText(j)}:{' '}
          <Link to={portPath(j.host.id, j.port.id)} className="text-brand hover:underline">
            {j.host.name} {j.port.name}
          </Link>
        </li>
      ))}
      {jacks.length > 5 && (
        <li>
          <Link to="/tools/find/jacks" className="text-brand hover:underline">
            All wall jacks
          </Link>
        </li>
      )}
    </ul>
  )
}

function PasteDialog({ onClose, onFound }: { onClose: () => void; onFound: (lines: Line[]) => void }) {
  const [text, setText] = useState('')
  const find = useFindList()
  const lines = linesOf(text)
  const tooMany = lines.length > MOST_LINES
  const start = () => find.mutate(lines, { onSuccess: onFound })
  return (
    <Modal
      open
      onClose={onClose}
      title="Find several devices"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={find.isPending} disabled={lines.length === 0 || tooMany} onClick={start}>
            {lines.length > 1 ? `Find ${lines.length}` : 'Find'}
          </Button>
        </>
      }
    >
      <div className="grid gap-4">
        <FormError error={find.error} />
        <Field label="One on each line" help="MAC addresses, addresses, names or serial numbers" error={tooMany ? `At most ${MOST_LINES} at once.` : undefined}>
          {({ id, describedBy, invalid }) => (
            <textarea id={id} aria-describedby={describedBy} aria-invalid={invalid || undefined} rows={12} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} className="w-full rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm text-fg" />
          )}
        </Field>
      </div>
    </Modal>
  )
}
