import { useState } from 'react'
import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { useSettled } from '../list/picking'
import { fullTitle, type Problem, type ProblemPage } from '../problems/problems'
import { Time } from '../time/Time'
import { Button, Modal } from '../ui'
import type { ActionInput } from './actions'
import { afterText, peopleText, type Replay } from './replay'

/** Tries the action, as it is in the editor, on a problem of the past.
 * Nobody is told. */
export function ReplayDialog({ action, onClose }: { action: ActionInput; onClose: () => void }) {
  const [text, setText] = useState('')
  const [problem, setProblem] = useState<Problem | null>(null)
  const q = useSettled(text)
  const problems = useQuery({
    queryKey: ['problems', 'replay', q],
    queryFn: ({ signal }) => api<ProblemPage>('GET', `/problems?state=all&sort=opened&dir=desc&limit=20&q=${encodeURIComponent(q)}`, undefined, signal),
    placeholderData: keepPreviousData,
  })
  const replay = useMutation({ mutationFn: (p: Problem) => api<Replay>('POST', '/alert-actions/replay', { problem_id: p.id, action }) })
  const choose = (p: Problem) => {
    setProblem(p)
    replay.mutate(p)
  }
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title="Replay against a past problem"
      description="Nobody is told."
      footer={
        <>
          {problem && (
            <Button className="mr-auto" onClick={() => setProblem(null)}>
              Another problem
            </Button>
          )}
          <Button variant="primary" onClick={onClose}>
            Close
          </Button>
        </>
      }
    >
      {problem ? (
        <div className="min-h-72 space-y-3 text-sm">
          <p className="break-words font-semibold">
            {fullTitle(problem, problem.host.name)} <span className="font-normal text-muted">· <Time at={problem.opened_at} /></span>
          </p>
          <FormError error={replay.error} />
          {replay.isPending && <p className="text-muted">Working it out…</p>}
          {replay.data?.reason && <p>{replay.data.reason}</p>}
          {replay.data && !replay.data.reason && replay.data.entries.length === 0 && <p>Nobody would have been told.</p>}
          {replay.data && replay.data.entries.length > 0 && (
            <ol aria-label="What would have happened" className="max-h-96 divide-y divide-line/60 overflow-y-auto">
              {replay.data.entries.map((e, i) => (
                <li key={i} className="grid gap-x-4 py-2 sm:grid-cols-[9rem_minmax(0,1fr)_auto]">
                  <span className="font-medium">{e.kind === 'recovery' ? 'When it is over' : afterText(e.after_seconds)}</span>
                  {e.kind === 'wait' ? (
                    <span className="break-words text-warn">
                      <span aria-hidden>▲</span> Nobody: {e.reason}
                    </span>
                  ) : (
                    <span className="break-words">
                      {e.kind === 'ticket' ? 'A ticket is opened, unless there is one' : peopleText(e.people)}
                      {e.kind === 'repeat' && <span className="text-muted"> · again</span>}
                    </span>
                  )}
                  <span className="text-muted">
                    <Time at={e.at} />
                  </span>
                </li>
              ))}
            </ol>
          )}
          {replay.data?.more && <p className="text-muted">And so on.</p>}
        </div>
      ) : (
        <div className="space-y-3 text-sm">
          <input type="search" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()} aria-label="Search problems" placeholder="Search problems" maxLength={200} className="h-10 w-full rounded-md border border-line bg-bg px-3 placeholder:text-muted/70" />
          <ul aria-label="Problems" className="h-72 overflow-y-auto rounded-md border border-line">
            {problems.error ? (
              <li className="px-3 py-2 text-muted">Could not search: {problems.error.message}</li>
            ) : (
              problems.data?.items.map((p) => (
                <li key={p.id}>
                  <button type="button" onClick={() => choose(p)} className="flex w-full gap-3 px-3 py-2 text-left hover:bg-raised">
                    <span className="min-w-0 flex-1 break-words">{fullTitle(p, p.host.name)}</span>
                    <span className="text-muted">
                      <Time at={p.opened_at} />
                    </span>
                  </button>
                </li>
              ))
            )}
            {problems.data?.items.length === 0 && <li className="px-3 py-2 text-muted">Nothing found.</li>}
          </ul>
        </div>
      )}
    </Modal>
  )
}
