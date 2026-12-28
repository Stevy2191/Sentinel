import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput, cx } from '../ui'
import { count, usePolicies, type Policy } from './discovery'

type Draft = Pick<Policy, 'name' | 'look_for' | 'watch'> & { id: number | null }
const NEW: Draft = { id: null, name: '', look_for: ['snmp', 'https'], watch: ['snmp', 'https'] }
const without = (all: string[], key: string) => all.filter((k) => k !== key)

/** What scans look for, and what of that gets a check. */
export function PoliciesDialog({ onClose }: { onClose: () => void }) {
  const client = useQueryClient()
  const all = usePolicies()
  const [edited, setD] = useState<Draft | null>(null)
  const first = all.data?.policies[0]
  const d = edited ?? first
  const again = () => client.invalidateQueries({ queryKey: ['discovery'] })
  const save = useMutation({
    mutationFn: ({ id, name, look_for, watch }: Draft) => api<Policy>(id === null ? 'POST' : 'PUT', `/discovery/policies${id === null ? '' : `/${id}`}`, { name, look_for, watch }),
    onSuccess: async (p) => {
      await again()
      setD(p)
    },
  })
  const remove = useMutation({
    mutationFn: (id: number) => api('DELETE', `/discovery/policies/${id}`),
    onSuccess: async () => {
      await again()
      setD(null)
    },
  })
  const open = (next: Draft) => {
    save.reset()
    remove.reset()
    setD(next)
  }
  const saved = all.data?.policies.find((p) => p.id === d?.id)
  const changed = !saved || !d || JSON.stringify([saved.name, saved.look_for, saved.watch]) !== JSON.stringify([d.name, d.look_for, d.watch])
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title="Detection policies"
      footer={
        <>
          {saved && (
            <Button className="mr-auto" busy={remove.isPending} disabled={saved.scans > 0} title={saved.scans > 0 ? `${count(saved.scans, 'scan uses', 'scans use')} it.` : undefined} onClick={() => remove.mutate(saved.id)}>
              Delete
            </Button>
          )}
          <Button onClick={onClose}>Close</Button>
          <Button variant="primary" busy={save.isPending} disabled={!d || !changed || !d.name.trim()} onClick={() => d && save.mutate({ ...d, name: d.name.trim() })}>
            Save
          </Button>
        </>
      }
    >
      <div className="grid gap-5 sm:grid-cols-[12rem_1fr]">
        <ul aria-label="Policies" className="space-y-1">
          {all.data?.policies.map((p) => (
            <li key={p.id}>
              <button type="button" aria-current={p.id === d?.id || undefined} onClick={() => open(p)} className={cx('w-full rounded-md px-3 py-2 text-left text-sm', p.id === d?.id ? 'bg-raised font-medium' : 'text-muted hover:text-fg')}>
                {p.name}
              </button>
            </li>
          ))}
          <li>
            <button type="button" aria-current={d?.id === null || undefined} onClick={() => open(NEW)} className={cx('w-full rounded-md px-3 py-2 text-left text-sm text-brand', d?.id === null && 'bg-raised')}>
              + New policy
            </button>
          </li>
        </ul>
        {d && (
          <div className="space-y-4">
            <TextInput label="Name" required maxLength={64} value={d.name} onChange={(e) => setD({ ...d, name: e.target.value })} error={fieldError(save.error, 'name')} />
            <table className="w-full text-sm" aria-label="What to look for">
              <thead>
                <tr className="border-b border-line text-left text-muted">
                  <th className="py-2 font-medium">Service</th>
                  <th className="py-2 font-medium">Port</th>
                  <th className="py-2 font-medium">Look for it</th>
                  <th className="py-2 font-medium">Watch it</th>
                </tr>
              </thead>
              <tbody>
                {all.data?.looks.map((l) => {
                  const on = d.look_for.includes(l.key)
                  return (
                    <tr key={l.key} className="border-b border-line/60 last:border-0">
                      <td className="py-2">{l.name}</td>
                      <td className="py-2 font-mono text-muted">{l.port}</td>
                      <td className="py-2">
                        <input
                          type="checkbox"
                          className="h-4 w-4 accent-brand"
                          aria-label={`Look for ${l.name}`}
                          checked={on}
                          onChange={(e) => setD({ ...d, look_for: e.target.checked ? [...d.look_for, l.key] : without(d.look_for, l.key), watch: e.target.checked ? [...d.watch, l.key] : without(d.watch, l.key) })}
                        />
                      </td>
                      <td className="py-2">
                        <input type="checkbox" className="h-4 w-4 accent-brand" aria-label={`Watch ${l.name}`} disabled={!on} checked={on && d.watch.includes(l.key)} onChange={(e) => setD({ ...d, watch: e.target.checked ? [...d.watch, l.key] : without(d.watch, l.key) })} />
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
            <FormError error={save.error ?? remove.error} shown={['name']} />
          </div>
        )}
      </div>
    </Modal>
  )
}
