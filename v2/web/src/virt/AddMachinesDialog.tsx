import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { FolderPicker } from '../folders/FolderPicker'
import { useFolders } from '../inventory/queries'
import { count } from '../system/health'
import { Button, Checkbox, Modal, STICKY_HEAD, useToast } from '../ui'
import { KIND, type Machine } from './virt'

const CHECKS = [
  { id: 'running', name: 'Running', about: 'A problem when it stops by itself. One that a person shut down in Proxmox is not.', on: true },
  { id: 'ping', name: 'Ping', about: 'For those whose address is known.', on: true },
  { id: 'load', name: 'CPU and memory', about: 'As Proxmox sees them. The agent knows better.', on: true },
  { id: 'backup', name: 'Backup', about: 'A problem when the last one failed or is older than a week.', on: true },
]

interface Added {
  added: Array<{ id: number; name: string }>
  failed: Array<{ id: number; error: string }>
}

/** Machines that become hosts, all with the same checks. */
export function AddMachinesDialog({ machines, onClose }: { machines: Machine[]; onClose: () => void }) {
  const folders = useFolders()
  const client = useQueryClient()
  const toast = useToast()
  const [folder, setFolder] = useState('')
  const [checks, setChecks] = useState(new Set(CHECKS.filter((c) => c.on).map((c) => c.id)))
  const [one] = machines
  const folderId = Number(folder || folders.data?.[0]?.id)
  const add = useMutation({
    mutationFn: (ids: number[]) => api<Added>('POST', '/virtualization/machines/add', { ids, folder_id: folderId, checks: [...checks] }),
    onSuccess: async ({ added, failed }) => {
      await client.invalidateQueries()
      if (added.length > 0) toast.push({ kind: 'success', title: `${added.length === 1 && added[0] ? `${added[0].name} was` : `${count(added.length, 'host')} were`} added` })
      if (failed.length === 0) onClose()
    },
  })
  const failed = new Map(add.data?.failed.map((f) => [f.id, f.error]))
  // Only those that did not work are left after a try.
  const left = add.data ? machines.filter((m) => failed.has(m.id)) : machines
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={machines.length === 1 && one ? `Add ${one.name}` : `Add ${count(machines.length, 'machine')}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={add.isPending} disabled={!folderId} onClick={() => add.mutate(left.map((m) => m.id))}>
            {add.data ? 'Try again' : `Add ${count(machines.length, 'host')}`}
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <div className="max-h-60 overflow-auto">
          <table className="w-full text-sm" aria-label="Machines to add">
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="py-2 pr-3 font-medium">Name</th>
                <th className="py-2 pr-3 font-medium">Address</th>
                <th className="py-2 pr-3 font-medium">Type</th>
                <th className="py-2 font-medium">Node</th>
              </tr>
            </thead>
            <tbody>
              {left.map((m) => (
                <tr key={m.id} className="border-b border-line/60 last:border-0">
                  <th scope="row" className="py-2 pr-3 text-left font-medium">
                    {m.name}
                    {failed.has(m.id) && (
                      <span role="alert" className="block font-normal text-crit">
                        <span aria-hidden>✕ </span>
                        {failed.get(m.id)}
                      </span>
                    )}
                  </th>
                  <td className="py-2 pr-3">{m.addresses[0] ?? <span className="text-muted">Not known</span>}</td>
                  <td className="py-2 pr-3">{KIND[m.kind]}</td>
                  <td className="py-2">{m.node}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <FolderPicker folders={folders.data} value={folder || String(folders.data?.[0]?.id ?? '')} onChange={setFolder} error={fieldError(add.error, 'folder_id')} />
        <fieldset>
          <legend className="mb-2 text-sm font-medium">What to watch</legend>
          <div className="grid gap-2.5 sm:grid-cols-2">
            {CHECKS.map((c) => (
              <Checkbox
                key={c.id}
                label={c.name}
                help={c.about}
                checked={checks.has(c.id)}
                onChange={(e) => {
                  const next = new Set(checks)
                  if (e.target.checked) next.add(c.id)
                  else next.delete(c.id)
                  setChecks(next)
                }}
              />
            ))}
          </div>
        </fieldset>
        <FormError error={add.error} shown={['folder_id']} />
      </div>
    </Modal>
  )
}
