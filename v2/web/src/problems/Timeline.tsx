import { useState, type RefObject } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Time } from '../time/Time'
import { Button, Card, Checkbox, Pager, ScrollBox, cx } from '../ui'
import { eventTitle, type ActionResult, type ProblemEvent } from './problems'
import { useEvents } from './events'

const PAGE = 50

interface TimelineProps {
  problem: number
  /** The comment box, or nothing for who may not write. */
  comment?: RefObject<HTMLInputElement>
}

/** What happened to a problem, oldest first; it opens at its newest page. */
export function Timeline({ problem, comment }: TimelineProps) {
  const events = useEvents(problem)
  const [chosen, setChosen] = useState<number | null>(null)
  const last = Math.max(1, Math.ceil((events.data?.length ?? 0) / PAGE))
  const page = Math.min(chosen ?? last, last)
  return (
    <Card title="Timeline">
      {events.isPending ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : events.isError && !events.data ? (
        <ErrorState error={events.error} what="the timeline" onRetry={() => void events.refetch()} />
      ) : (
        <>
          <ScrollBox key={page} label="Timeline">
            <ol className="space-y-3 text-sm">
              {events.data.slice((page - 1) * PAGE, page * PAGE).map((e) => (
                <Event key={e.id} event={e} />
              ))}
            </ol>
          </ScrollBox>
          <Pager label="Pages of the timeline" page={page} size={PAGE} total={events.data.length} onPage={(n) => setChosen(n === last ? null : n)} />
        </>
      )}
      {comment && <CommentBox problem={problem} input={comment} />}
    </Card>
  )
}

function Event({ event: e }: { event: ProblemEvent }) {
  return (
    <li className="grid grid-cols-[6.5rem_minmax(0,1fr)] gap-x-3">
      <span className="text-muted">
        <Time at={e.at} />
      </span>
      <div className="min-w-0">
        <p className={cx(['opened', 'closed'].includes(e.kind) && 'font-semibold')}>
          {eventTitle(e)}
          {e.kind === 'suppressed' && typeof e.detail.until === 'string' && (
            <>
              {' until '}
              <Time at={e.detail.until} />
            </>
          )}
        </p>
        {typeof e.detail.reason === 'string' && <p className="text-muted">{e.detail.reason}</p>}
        {typeof e.detail.error === 'string' && <p className="break-words text-muted">{e.detail.error}</p>}
        {/* From the device or a person: always plain text. */}
        {e.text && <p className="whitespace-pre-wrap break-words text-muted">{e.text}</p>}
      </div>
    </li>
  )
}

function CommentBox({ problem, input }: { problem: number; input: RefObject<HTMLInputElement> }) {
  const client = useQueryClient()
  const [note, setNote] = useState('')
  const [fixed, setFixed] = useState(false)
  const post = useMutation({
    mutationFn: () => api<ActionResult>('POST', '/problems/actions', { ids: [problem], action: 'comment', note: note.trim(), fixed }),
    onSuccess: () => {
      setNote('')
      setFixed(false)
      return client.invalidateQueries({ queryKey: ['problems'] })
    },
  })
  return (
    <form
      className="mt-4 space-y-2"
      onSubmit={(e) => {
        e.preventDefault()
        if (note.trim()) post.mutate()
      }}
    >
      <div className="flex gap-2">
        <input
          ref={input}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          aria-label="Comment"
          placeholder="Add a comment…"
          maxLength={5000}
          className="h-10 min-w-0 flex-1 rounded-md border border-line bg-bg px-3 text-sm text-fg placeholder:text-muted/70"
        />
        <Button type="submit" disabled={!note.trim()} busy={post.isPending}>
          Post
        </Button>
      </div>
      <Checkbox label="This fixed it" checked={fixed} onChange={(e) => setFixed(e.target.checked)} />
      <FormError error={post.error} />
    </form>
  )
}
