import { useMemo, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import type { KnownDevice, Port } from '../devices/ports'
import { FormError } from '../feedback/FormError'
import { Button, Modal, useToast } from '../ui'
import { SimplePanel } from './SimplePanel'
import { fitOf, fits, groupsOf, numbersOf, panelOf, type PortGroup } from './layout'
import { PANELS, type SavedPanel } from './saved'

interface LayoutDialogProps {
  model: string
  device: KnownDevice
  ports: Port[]
  saved?: SavedPanel
  onClose: () => void
}

const CONTROL = 'h-9 w-full min-w-0 rounded-md border border-line bg-bg px-2 text-sm text-fg'

/** Says where the ports of a model really are, for every device of it. */
export function LayoutDialog({ model, device, ports, saved, onClose }: LayoutDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const about = useMemo(() => ({ model, description: device.description }), [model, device])
  const [groups, setGroups] = useState<PortGroup[]>(() => {
    const now = panelOf(ports, { ...about, saved: saved?.groups })
    return now[0] ? groupsOf(now[0]) : []
  })
  const units = useMemo(() => panelOf(ports, { ...about, saved: groups }), [ports, about, groups])
  // Every switch of a stack has to fit.
  const fit = useMemo(() => units.map((u) => fitOf(groups, [...u.main.keys()])).find((f) => !fits(f)) ?? { missing: [], extra: [] }, [units, groups])
  const done = async (title: string) => {
    await client.invalidateQueries({ queryKey: PANELS })
    toast.push({ kind: 'success', title })
    onClose()
  }
  const save = useMutation({ mutationFn: () => api('PUT', '/front-panels', { model, groups }), onSuccess: () => done('Front panel saved') })
  const reset = useMutation({ mutationFn: () => api('DELETE', `/front-panels?model=${encodeURIComponent(model)}`), onSuccess: () => done('Back to Sentinel’s own layout') })

  const change = (i: number, part: Partial<PortGroup>) => setGroups((all) => all.map((g, k) => (k === i ? { ...g, ...part } : g)))
  const moveLeft = (i: number) => setGroups((all) => [...all.slice(0, i - 1), ...all.slice(i, i + 1), ...all.slice(i - 1, i), ...all.slice(i + 1)])
  const add = () => {
    const placed = new Set(groups.flatMap(numbersOf))
    const left = (units[0] ? [...units[0].main.keys()] : []).filter((n) => !placed.has(n))
    const first = left[0] ?? Math.max(0, ...placed) + 1
    let last = first
    while (left.includes(last + 1)) last++
    setGroups([...groups, { first, last, kind: 'rj45', rows: 1 }])
  }
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={`Front panel of ${model}`}
      description="Groups of ports from left to right, for every device of this model."
      footer={
        <>
          {saved && (
            <Button variant="ghost" busy={reset.isPending} onClick={() => reset.mutate()}>
              Use Sentinel’s own layout
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={!fits(fit)} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <ul className="space-y-2" aria-label="Groups">
          {groups.map((g, i) => (
            <li key={i} className="grid grid-cols-2 items-center gap-2 sm:grid-cols-[5rem_auto_5rem_8rem_1fr_auto]">
              <input type="number" min={1} className={CONTROL} aria-label={`Group ${i + 1}, first port`} value={Number.isNaN(g.first) ? '' : g.first} onChange={(e) => change(i, { first: e.target.valueAsNumber })} />
              <span className="hidden text-sm text-muted sm:block">to</span>
              <input type="number" min={1} className={CONTROL} aria-label={`Group ${i + 1}, last port`} value={Number.isNaN(g.last) ? '' : g.last} onChange={(e) => change(i, { last: e.target.valueAsNumber })} />
              <select className={CONTROL} aria-label={`Group ${i + 1}, type`} value={g.kind} onChange={(e) => change(i, { kind: e.target.value === 'sfp' ? 'sfp' : 'rj45' })}>
                <option value="rj45">RJ45</option>
                <option value="sfp">SFP</option>
              </select>
              <select
                className={CONTROL}
                aria-label={`Group ${i + 1}, rows`}
                value={g.rows === 1 ? 'one' : g.across ? 'across' : 'odd'}
                onChange={(e) => change(i, { rows: e.target.value === 'one' ? 1 : 2, across: e.target.value === 'across' })}
              >
                <option value="one">One row</option>
                <option value="odd">Two rows, odd numbers above</option>
                <option value="across">Two rows, one after the other</option>
              </select>
              <span className="flex gap-1">
                <Button size="sm" variant="ghost" disabled={i === 0} aria-label={`Move group ${i + 1} to the left`} onClick={() => moveLeft(i)}>
                  ↑
                </Button>
                <Button size="sm" variant="ghost" aria-label={`Remove group ${i + 1}`} onClick={() => setGroups(groups.filter((_, k) => k !== i))}>
                  ✕
                </Button>
              </span>
            </li>
          ))}
        </ul>
        <Button size="sm" disabled={groups.length >= 16} onClick={add}>
          Add group
        </Button>
        <div className="space-y-3 rounded-lg border border-line p-4">
          {fits(fit) ? (
            units.map((u) => (
              <div key={u.unit}>
                {u.label && <p className="mb-1.5 text-xs font-semibold text-muted">{u.label}</p>}
                <SimplePanel unit={u} dark={false} onOpen={() => {}} />
              </div>
            ))
          ) : (
            <div role="status" className="space-y-1 text-sm text-warn">
              {fit.missing.length > 0 && <p>In no group yet: {ranges(fit.missing)}</p>}
              {fit.extra.length > 0 && <p>Not on this device, or in two groups: {ranges(fit.extra)}</p>}
            </div>
          )}
        </div>
        <FormError error={save.error ?? reset.error} shown={[]} />
      </div>
    </Modal>
  )
}

/** `1 to 4, 9`. */
function ranges(numbers: number[]): string {
  const runs: Array<[number, number]> = []
  for (const n of numbers) {
    const last = runs.at(-1)
    if (last && n === last[1] + 1) last[1] = n
    else runs.push([n, n])
  }
  return runs.map(([a, b]) => (a === b ? `${a}` : `${a} to ${b}`)).join(', ')
}
