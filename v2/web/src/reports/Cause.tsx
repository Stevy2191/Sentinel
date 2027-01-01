import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import type { Problem } from '../problems/problems'
import { Button } from '../ui'
import { CAUSES } from './api'

/** What a problem came from, as people say. Reports count by it. */
export function Cause({ problem: p }: { problem: Problem }) {
  const key = ['reports', 'cause', p.id]
  const client = useQueryClient()
  const mayAct = can(useMe(), 'problems.act')
  const now = useQuery({ queryKey: key, queryFn: ({ signal }) => api<{ cause: string | null }>('GET', `/problems/${p.id}/cause`, undefined, signal) })
  const save = useMutation({
    mutationFn: (cause: string | null) => api('PUT', `/problems/${p.id}/cause`, { cause }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['reports'] }),
  })
  const cause = save.isPending ? save.variables : now.data?.cause
  if (!mayAct) return CAUSES.find((c) => c.value === cause)?.label ?? <span className="text-muted">Not set</span>
  return (
    <>
      <select aria-label="Cause" value={cause ?? ''} disabled={!now.data} onChange={(e) => save.mutate(e.target.value || null)} className="h-8 max-w-full rounded-md border border-line bg-bg px-2 text-sm">
        <option value="">Not set</option>
        {CAUSES.map((c) => (
          <option key={c.value} value={c.value}>
            {c.label}
          </option>
        ))}
      </select>
      <FormError error={save.error} />
    </>
  )
}

/** Starts the report about one problem. */
export function MakeReport({ problem }: { problem: number }) {
  const go = useNavigate()
  const may = can(useMe(), 'reports.manage')
  const make = useMutation({ mutationFn: () => api<{ id: number }>('POST', '/reports', { problems: [problem] }), onSuccess: ({ id }) => void go(`/reports/${id}`) })
  if (!may) return null
  return (
    <>
      <Button busy={make.isPending} onClick={() => make.mutate()}>
        Make a report
      </Button>
      <FormError error={make.error} />
    </>
  )
}
