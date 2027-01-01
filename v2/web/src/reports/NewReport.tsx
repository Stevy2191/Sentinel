import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link, useNavigate } from 'react-router'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { useSettled } from '../list/picking'
import { fullTitle, type ProblemPage } from '../problems/problems'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { Button, Modal, Tabs } from '../ui'
import { STARTS } from './starts'

/** Asks what a new report is about: incidents that happened, or a period. */
export function NewReport({ onClose }: { onClose: () => void }) {
  const [about, setAbout] = useState<'incident' | 'period'>('incident')
  const [q, setQ] = useState('')
  const [picked, setPicked] = useState<number[]>([])
  const asked = useSettled(q)
  const go = useNavigate()
  const found = useQuery({
    queryKey: ['problems', 'for-report', asked],
    queryFn: ({ signal }) => api<ProblemPage>('GET', `/problems?${new URLSearchParams({ state: 'all', symptoms: 'false', sort: 'opened', dir: 'desc', limit: '50', ...(asked && { q: asked }) })}`, undefined, signal),
    enabled: about === 'incident',
  })
  const make = useMutation({ mutationFn: () => api<{ id: number }>('POST', '/reports', { problems: picked }), onSuccess: ({ id }) => void go(`/reports/${id}`) })
  return (
    <Modal
      open
      size="lg"
      onClose={onClose}
      title="New report"
      footer={
        about === 'incident' && (
          <Button variant="primary" busy={make.isPending} disabled={picked.length === 0} onClick={() => make.mutate()}>
            Make the report
          </Button>
        )
      }
    >
      <Tabs
        label="What it is about"
        value={about}
        onChange={setAbout}
        items={[
          { key: 'incident', label: 'One incident' },
          { key: 'period', label: 'A period, once or on a schedule' },
        ]}
      >
        {about === 'incident' ? (
          <div className="space-y-3">
            <input type="search" aria-label="Search problems" placeholder="Search problems" value={q} onChange={(e) => setQ(e.target.value)} className="h-10 w-full rounded-md border border-line bg-bg px-3 text-sm" />
            <ul aria-label="Problems" className="h-80 space-y-0.5 overflow-y-auto text-sm">
              {found.data?.items.map((p) => (
                <li key={p.id}>
                  <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 hover:bg-raised">
                    <input type="checkbox" className="h-4 w-4" checked={picked.includes(p.id)} onChange={(e) => setPicked(e.target.checked ? [...picked, p.id] : picked.filter((x) => x !== p.id))} />
                    <span className="min-w-0 flex-1 truncate font-medium">{fullTitle(p, p.host.name)}</span>
                    <span className="shrink-0 text-muted">{p.site?.name}</span>
                    <span className="w-28 shrink-0 text-right text-muted">
                      <Time at={p.opened_at} />
                    </span>
                    <span className="w-20 shrink-0 text-right tabular-nums">
                      <Lasted from={p.opened_at} to={p.closed_at} />
                    </span>
                  </label>
                </li>
              ))}
              {found.data?.items.length === 0 && <li className="px-2 py-2 text-muted">Nothing found.</li>}
            </ul>
            <FormError error={make.error ?? found.error} />
          </div>
        ) : (
          <ul className="grid gap-2 sm:grid-cols-2">
            {STARTS.map((s) => (
              <li key={s.key}>
                <Link to={`/reports/saved/new?from=${s.key}`} className="block h-full rounded-md bg-raised/60 px-4 py-3 hover:bg-raised">
                  <span className="block font-medium">{s.name}</span>
                  <span className="mt-1 block text-sm text-muted">{s.about}</span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </Tabs>
    </Modal>
  )
}
