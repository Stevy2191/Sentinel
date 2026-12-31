import { useState } from 'react'
import { useMutation, useQueries, useQueryClient } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import { modelText, offerKey, recommended, toCheck, type Detected } from '../devices/devices'
import type { HostKind } from '../host/host-kinds'
import { hostKind } from '../host/host-kinds'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Checkbox, Modal, STICKY_HEAD, Select, cx, useToast } from '../ui'
import { OFFERED, toService } from './picks'

export interface Candidate {
  key: string
  name: string
  address: string
  /** What it seems to be, until it says so itself. */
  kind: HostKind
}

interface Row extends Candidate {
  /** Where it was asked: the address once it is typed. */
  asked: string
  /** Chosen by a person. */
  picked: HostKind | null
  error: string | null
}

const KINDS: HostKind[] = ['network', 'ups', 'printer', 'device']
/** Hosts on their way at once. */
const AT_ONCE = 3
const FIELD = 'h-9 w-full min-w-0 rounded-md border border-line bg-bg px-2.5 text-sm aria-[invalid=true]:border-crit'

interface AddSeveralDialogProps {
  candidates: Candidate[]
  folder: number
  /** Those that were added, by the key of the candidate, before it closes. */
  onAdded?: (added: Array<{ key: string; id: number }>) => Promise<unknown>
  onClose: () => void
}

/** Adds hosts that something found, such as neighbors of a switch: each is
 * asked over SNMP what it is, and can be corrected before it is saved. */
export function AddSeveralDialog({ candidates, folder: start, onAdded, onClose }: AddSeveralDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const folders = useFolders()
  const [folder, setFolder] = useState(start)
  const [watch, setWatch] = useState(true)
  const [rows, setRows] = useState<Row[]>(() => candidates.map((c) => ({ ...c, asked: c.address, picked: null, error: null })))
  const change = (key: string, part: Partial<Row>) => setRows((all) => all.map((r) => (r.key === key ? { ...r, ...part } : r)))
  const asked = useQueries({
    queries: rows.map((r) => ({
      queryKey: ['detect', folder, r.asked],
      queryFn: ({ signal }: { signal: AbortSignal }) => api<Detected>('POST', '/devices/detect', { address: r.asked, folder_id: folder, credential_ids: [] }, signal),
      enabled: r.asked !== '',
      retry: false,
      staleTime: Infinity,
    })),
  })
  const found = (i: number) => (asked[i]?.data?.ok ? asked[i].data : null)
  const looking = asked.some((a) => a.isFetching)
  const save = useMutation({
    mutationFn: async () => {
      const failed = new Map<string, string>()
      const added: Array<{ key: string; id: number }> = []
      const left = rows.map((r, i) => ({ r, d: found(i) }))
      const work = async () => {
        for (let n = left.shift(); n; n = left.shift()) {
          const { r, d } = n
          const wanted = recommended(d?.offers ?? [])
          const read = watch && d ? d.offers.filter((o) => wanted.has(offerKey(o.params))).map(toCheck) : []
          await api<{ id: number }>('POST', '/hosts', {
            folder_id: folder,
            name: r.name.trim(),
            kind: r.picked ?? d?.kind ?? r.kind,
            address: r.address.trim(),
            dns_name: null,
            check_mode: 'icmp',
            credential_id: d?.credential?.id,
            services: [...OFFERED.filter((p) => p.id === 'ping').map(toService), ...read],
          })
            .then((h) => added.push({ key: r.key, id: h.id }))
            .catch((e: Error) => failed.set(r.key, e instanceof ApiError ? (Object.values(e.fields)[0] ?? e.message) : e.message))
        }
      }
      await Promise.all(Array.from({ length: AT_ONCE }, work))
      if (added.length > 0) await onAdded?.(added)
      return failed
    },
    onSuccess: async (failed) => {
      const added = rows.length - failed.size
      if (added > 0) toast.push({ kind: 'success', title: added === 1 ? '1 host was added' : `${added} hosts were added` })
      await client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== 'detect' })
      if (failed.size === 0) return onClose()
      // Those that are in go; the others say why, and can be saved again.
      setRows((all) => all.filter((r) => failed.has(r.key)).map((r) => ({ ...r, error: failed.get(r.key) ?? null })))
    },
  })
  const ready = rows.length > 0 && rows.every((r) => r.name.trim() && r.address.trim())
  return (
    <Modal
      open
      onClose={onClose}
      size="xl"
      title={rows.length === 1 ? 'Add 1 host' : `Add ${rows.length} hosts`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={!ready || looking} onClick={() => save.mutate()}>
            {looking ? 'Looking at them…' : rows.length === 1 ? 'Add 1 host' : `Add ${rows.length} hosts`}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="max-h-96 overflow-y-auto">
          <table className="w-full table-fixed text-sm" aria-label="Hosts to add">
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="w-[27%] py-2 pr-3 font-medium">Name</th>
                <th className="w-[20%] py-2 pr-3 font-medium">Address</th>
                <th className="w-[23%] py-2 pr-3 font-medium">Type</th>
                <th className="py-2 pr-3 font-medium">What it says it is</th>
                <th className="w-8">
                  <span className="sr-only">Leave out</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r, i) => {
                const d = found(i)
                return (
                  <tr key={r.key} className="border-b border-line/60 align-top last:border-0">
                    <td className="py-1.5 pr-3">
                      <input aria-label={`Name of ${r.key}`} aria-invalid={!r.name.trim() || r.error !== null} className={FIELD} value={r.name} onChange={(e) => change(r.key, { name: e.target.value, error: null })} />
                      {r.error && <p className="mt-1 text-xs text-crit">{r.error}</p>}
                    </td>
                    <td className="py-1.5 pr-3">
                      <input aria-label={`Address of ${r.key}`} aria-invalid={!r.address.trim()} className={cx(FIELD, 'font-mono')} value={r.address} onChange={(e) => change(r.key, { address: e.target.value, error: null })} onBlur={() => change(r.key, { asked: r.address.trim() })} />
                    </td>
                    <td className="py-1.5 pr-3">
                      <select aria-label={`Type of ${r.key}`} className={FIELD} value={r.picked ?? d?.kind ?? r.kind} onChange={(e) => change(r.key, { picked: e.target.value as HostKind })}>
                        {KINDS.map((k) => (
                          <option key={k} value={k}>
                            {hostKind(k).title}
                          </option>
                        ))}
                      </select>
                    </td>
                    <td className="py-3 pr-3 text-muted">
                      {asked[i]?.isFetching ? 'Looking…' : d ? <span className="text-fg">{modelText(d.facts) || d.profile?.name}</span> : <span title={asked[i]?.data?.message ?? asked[i]?.error?.message}>{asked[i]?.data?.answered ? 'Answers, but cannot be read' : 'No answer over SNMP'}</span>}
                    </td>
                    <td className="py-3 text-right">
                      <button type="button" aria-label={`Leave out ${r.key}`} title="Leave out" className="text-muted hover:text-fg" onClick={() => setRows((all) => all.filter((x) => x.key !== r.key))}>
                        ✕
                      </button>
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        <div className="grid items-end gap-4 sm:grid-cols-2">
          <Select label="Folder for all of them" value={String(folder)} onChange={(e) => setFolder(Number(e.target.value))} options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))} help="Its SNMP credentials are tried on each." />
          <div className="sm:pb-6">
            <Checkbox label="Watch what Sentinel recommends for each" checked={watch} onChange={(e) => setWatch(e.target.checked)} />
          </div>
        </div>
      </div>
    </Modal>
  )
}
