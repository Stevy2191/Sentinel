import { useState } from 'react'
import { EmptyState } from '../feedback/EmptyState'
import { DataTable, type DataColumn } from '../list/DataTable'
import { PAGE_SIZE } from '../list/list-state'
import { Time } from '../time/Time'
import { Button, Modal, TextInput, useToast } from '../ui'
import { checksText, count, useAddFound, useFound, useIgnore, useRemoveFound, viaText, whatText, type Found } from './discovery'
import { ReviewDialog } from './ReviewDialog'

const NONE: ReadonlySet<number> = new Set()

const BASE: DataColumn<Found>[] = [
  { key: 'address', header: 'Address', fixed: true, phone: 'title', className: 'font-mono', render: (f) => <span title={f.addresses.length ? `Also ${f.addresses.join(', ')}` : undefined}>{f.address}</span> },
  { key: 'name', header: 'Name', phone: 'line', blank: (f) => f.name === f.address, render: (f) => (f.name === f.address ? <span className="text-muted">—</span> : <span className="font-medium">{f.name}</span>) },
  { key: 'what', header: 'What it is', render: (f) => <span title={f.description ?? undefined}>{whatText(f) || <span className="text-muted">—</span>}</span> },
  { key: 'site', header: 'Folder', render: (f) => f.folder.name },
]
const SEEN: DataColumn<Found>[] = [
  { key: 'via', header: 'Seen via', render: (f) => <span title={f.scan ? `Scan: ${f.scan.name}` : undefined}>{viaText(f.via)}</span> },
  { key: 'seen', header: 'Last seen', render: (f) => <Time at={f.last_seen} style="relative" /> },
]

/** What scans found: to add as hosts, to ignore, or to take off the list. With `ignored`, those
 * that nobody wants. */
export function Inbox({ ignored = false, onScan }: { ignored?: boolean; onScan?: () => void }) {
  const toast = useToast()
  const found = useFound(ignored)
  const [picked, setPicked] = useState(NONE)
  const [page, setPage] = useState(1)
  const [open, setOpen] = useState<Found | null>(null)
  const [ignoring, setIgnoring] = useState(false)
  const [errors, setErrors] = useState<ReadonlyMap<number, string>>(new Map())
  // Said in the footer: a message would cover the buttons there.
  const [done, setDone] = useState('')
  const add = useAddFound()
  const put = useIgnore()
  const remove = useRemoveFound()
  const all = found.data
  const last = Math.max(1, Math.ceil((all?.length ?? 0) / PAGE_SIZE))
  const shown = Math.min(page, last)
  const selected = all?.filter((f) => picked.has(f.id)) ?? []
  const save = async (wishes: Parameters<typeof add.mutateAsync>[0]) => {
    const r = await add.mutateAsync(wishes).catch((e: Error) => {
      toast.push({ kind: 'error', title: 'Not all of them were added', detail: e.message })
      return null
    })
    if (!r) return false
    setDone(r.added.length ? `${count(r.added.length, 'host was', 'hosts were')} added` : '')
    setErrors(new Map(r.failed.map((f) => [f.id, f.error])))
    // Those that failed stay chosen.
    setPicked(new Set(r.failed.map((f) => f.id)))
    return r.failed.length === 0
  }
  const own: DataColumn<Found>[] = ignored
    ? [
        { key: 'by', header: 'Ignored by', render: (f) => f.ignored && <>{f.ignored.by}, <Time at={f.ignored.at} style="relative" /></> },
        { key: 'why', header: 'Why', render: (f) => f.ignored?.why || <span className="text-muted">—</span> },
      ]
    : [
        {
          key: 'checks',
          header: 'Will monitor',
          render: (f) => (
            <>
              <span title={f.checks.map((c) => c.name).join('\n')}>{checksText(f.checks)}</span>{' '}
              <button type="button" aria-label={`Review ${f.name}`} className="text-brand hover:underline" onClick={() => setOpen(f)}>
                Review
              </button>
              {errors.has(f.id) ? <span className="block whitespace-normal text-xs text-crit">{errors.get(f.id)}</span> : f.not_added && <span className="block whitespace-normal text-xs text-warn">{f.not_added}</span>}
            </>
          ),
        },
      ]
  return (
    <>
      <DataTable
        label={ignored ? 'Ignored devices' : 'Found devices'}
        noun="devices"
        columns={[...BASE, ...own, ...SEEN]}
        hidden={[]}
        rows={all?.slice((shown - 1) * PAGE_SIZE, shown * PAGE_SIZE)}
        total={all?.length}
        rowKey={(f) => f.id}
        sort={null}
        onSort={() => {}}
        page={shown}
        onPage={setPage}
        error={found.error}
        onRetry={() => void found.refetch()}
        selection={{ selected: new Set(selected.map((f) => f.id)), onChange: setPicked, nameOf: (id) => all?.find((f) => f.id === id)?.name ?? '' }}
        actions={
          selected.length === 0 ? (
            done && <span role="status">{done}</span>
          ) : (
            <>
              <span className="tabular-nums">{selected.length.toLocaleString('en-US')} selected</span>
              {all && selected.length < all.length && (
                <Button size="sm" variant="ghost" onClick={() => setPicked(new Set(all.map((f) => f.id)))}>
                  Select all {all.length.toLocaleString('en-US')}
                </Button>
              )}
              <Button size="sm" variant="ghost" onClick={() => setPicked(NONE)}>
                Unselect all
              </Button>
              {ignored ? (
                <Button size="sm" variant="primary" busy={put.isPending} onClick={() => put.mutate({ ids: selected.map((f) => f.id) }, { onSuccess: () => setPicked(NONE), onError: (e) => toast.push({ kind: 'error', title: 'Nothing was changed', detail: e.message }) })}>
                  Do not ignore
                </Button>
              ) : (
                <>
                  <Button
                    size="sm"
                    disabled={add.isPending}
                    busy={remove.isPending}
                    title="A later scan shows them again if they are still there"
                    onClick={() =>
                      remove.mutate(selected.map((f) => f.id), {
                        onSuccess: (n) => {
                          setPicked(NONE)
                          setDone(`${count(n, 'device was', 'devices were')} removed. A later scan shows them again if they are still there.`)
                        },
                        onError: (e) => toast.push({ kind: 'error', title: 'Not all of them were removed', detail: e.message }),
                      })
                    }
                  >
                    Remove from list
                  </Button>
                  <Button size="sm" disabled={add.isPending || remove.isPending} onClick={() => setIgnoring(true)}>
                    Ignore
                  </Button>
                  <Button size="sm" variant="primary" disabled={remove.isPending} busy={add.isPending} onClick={() => void save(selected.map((f) => ({ id: f.id })))}>
                    Add {count(selected.length, 'host')}
                  </Button>
                </>
              )}
            </>
          )
        }
        empty={
          ignored ? (
            <EmptyState title="Nothing is ignored" />
          ) : (
            <EmptyState title="Nothing new" joke="No strangers on the network. That you know of." action={onScan && <Button onClick={onScan}>Scan subnets</Button>}>
              Devices that a scan finds wait here until you add, ignore or remove them.
            </EmptyState>
          )
        }
      />
      {open && (
        <ReviewDialog
          title={open.address}
          facts={[
            ['It says it is', whatText(open)],
            ['DNS name', open.dns_name],
            ['Windows name', open.netbios],
            ['MAC address', open.mac && `${open.mac}${open.maker ? ` (${open.maker})` : ''}`],
            ['Also at', open.addresses.join(', ')],
            ['Serial number', open.facts.serial],
            ['Location', open.facts.location],
            ['Web page', open.web],
            ['SSH', open.ssh],
            ['Credential', open.credential?.name ?? null],
          ]}
          start={{ name: open.name, kind: open.kind, folder: open.folder.id, checks: open.checks.map((c) => c.name) }}
          checks={open.checks}
          action="Add host"
          busy={add.isPending}
          error={errors.has(open.id) ? new Error(errors.get(open.id)) : null}
          onSave={(r) => void save([{ id: open.id, name: r.name, kind: r.kind, folder_id: r.folder, checks: r.checks }]).then((ok) => ok && setOpen(null))}
          onClose={() => setOpen(null)}
        />
      )}
      {ignoring && (
        <IgnoreDialog
          many={selected.length}
          busy={put.isPending}
          onClose={() => setIgnoring(false)}
          onSave={(why) =>
            put.mutate(
              { ids: selected.map((f) => f.id), why },
              {
                onSuccess: () => {
                  setIgnoring(false)
                  setPicked(NONE)
                },
                onError: (e) => toast.push({ kind: 'error', title: 'Nothing was changed', detail: e.message }),
              },
            )
          }
        />
      )}
    </>
  )
}

function IgnoreDialog({ many, busy, onSave, onClose }: { many: number; busy: boolean; onSave: (why: string) => void; onClose: () => void }) {
  const [why, setWhy] = useState('')
  return (
    <Modal
      open
      onClose={onClose}
      size="sm"
      title={`Ignore ${count(many, 'device')}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy} onClick={() => onSave(why.trim())}>
            Ignore
          </Button>
        </>
      }
    >
      <TextInput label="Why (optional)" autoFocus maxLength={500} value={why} onChange={(e) => setWhy(e.target.value)} help="Scans will not propose it again." />
    </Modal>
  )
}
