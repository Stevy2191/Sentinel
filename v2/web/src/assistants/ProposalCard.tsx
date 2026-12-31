import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Time } from '../time/Time'
import { Button, Modal, TextInput } from '../ui'
import { Chip } from '../ui/Chip'
import { ASSISTANTS_KEY, fieldLines, valueText, type Proposal, type ProposalStep } from './assistants'

/** What an assistant wants to change. Yes does it at once. */
export function ProposalCard({ proposal: p, onDecided }: { proposal: Proposal; onDecided: (p: Proposal) => void }) {
  const client = useQueryClient()
  const [refusing, setRefusing] = useState(false)
  const [answer, setAnswer] = useState('')
  const settled = async (done: Proposal) => {
    setRefusing(false)
    onDecided(done)
    // Anything on any page may have changed.
    await client.invalidateQueries()
  }
  const yes = useMutation({ mutationFn: () => api<Proposal>('POST', `/assistants/proposals/${p.id}/approve`), onSuccess: settled, onError: () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY }) })
  const no = useMutation({ mutationFn: () => api<Proposal>('POST', `/assistants/proposals/${p.id}/reject`, { answer: answer || null }), onSuccess: settled })
  return (
    <article aria-label={p.title} className="border-t border-line px-5 py-4 first:border-0">
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <div className="min-w-0 flex-1 basis-72">
          <h3 className="font-semibold [overflow-wrap:anywhere]">
            <span className="mr-2 whitespace-nowrap font-normal text-muted">Plan {p.id}</span>
            {p.title}
          </h3>
          <p className="mt-0.5 text-xs text-muted">
            {p.app} · <Time at={p.created_at} style="relative" />
          </p>
          <p className="mt-2 max-w-prose whitespace-pre-line text-sm [overflow-wrap:anywhere]">{p.why}</p>
        </div>
        <div className="flex gap-2">
          <Button onClick={() => setRefusing(true)} disabled={yes.isPending}>
            No
          </Button>
          <Button variant="primary" busy={yes.isPending} onClick={() => yes.mutate()}>
            Yes, do it
          </Button>
        </div>
      </div>
      <ol className="mt-3 divide-y divide-line/60 rounded-lg border border-line">
        {p.steps.map((s, i) => (
          <Step key={i} step={s} n={i + 1} />
        ))}
      </ol>
      <FormError error={yes.error} />
      {refusing && (
        <Modal
          open
          onClose={() => setRefusing(false)}
          title={`No to plan ${p.id}, “${p.title}”`}
          size="sm"
          footer={
            <>
              <Button onClick={() => setRefusing(false)}>Cancel</Button>
              <Button variant="primary" busy={no.isPending} onClick={() => no.mutate()}>
                Say no
              </Button>
            </>
          }
        >
          <TextInput label={`Why, for ${p.app} (optional)`} maxLength={1000} value={answer} onChange={(e) => setAnswer(e.target.value)} />
          <FormError error={no.error} />
        </Modal>
      )}
    </article>
  )
}

function Step({ step: s, n }: { step: ProposalStep; n: number }) {
  const lines = fieldLines(s.fields)
  return (
    <li className="px-4 py-3 text-sm">
      <p className="[overflow-wrap:anywhere]">
        <span className="text-muted">{n}.</span> {s.does.replace(/\.$/, '')}
        {s.about.length > 0 && <>: {s.about.map((a) => `${a.kind} ${a.name}`).join(', ')}</>}
      </p>
      {(lines.length > 0 || s.left_out.length > 0 || s.takes_away.length > 0) && (
        <dl className="mt-2 grid grid-cols-[minmax(6rem,max-content)_minmax(0,1fr)] gap-x-4 gap-y-1 pl-5">
          {lines.map((f, i) => (
            <div key={i} className="contents">
              <dt className="text-muted">{f.field}</dt>
              <dd className="whitespace-pre-line [overflow-wrap:anywhere]">
                {f.before !== undefined && (
                  <>
                    <del className="text-muted">{valueText(f.before)}</del> <span aria-hidden>→</span>{' '}
                  </>
                )}
                {valueText(f.after)}
              </dd>
            </div>
          ))}
          {s.left_out.map((f) => (
            <div key={f.field} className="contents">
              <dt className="text-muted">{f.field.replaceAll('_', ' ')}</dt>
              <dd>
                <Chip kind="warn">May be emptied</Chip> <span className="text-muted">{valueText(f.before)}</span>
              </dd>
            </div>
          ))}
          {s.takes_away.length > 0 && (
            <div className="contents">
              <dt>
                <Chip kind="warn">Takes away</Chip>
              </dt>
              <dd>
                <ul>
                  {s.takes_away.map((l) => (
                    <li key={l} className="[overflow-wrap:anywhere]">
                      {l}
                    </li>
                  ))}
                </ul>
              </dd>
            </div>
          )}
        </dl>
      )}
    </li>
  )
}
