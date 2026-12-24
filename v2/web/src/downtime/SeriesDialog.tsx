import { useMemo, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { Facts } from '../problems/Facts'
import { Time } from '../time/Time'
import { Button, Modal, ScrollBox, useToast } from '../ui'
import { DowntimeForm } from './DowntimeForm'
import type { Calendar, Series } from './series'
import { SeriesWhen } from './SeriesWhen'
import { StateChip } from './StateChip'
import { When } from './When'

const DAY = 86_400_000

/** A downtime that comes back: its next times, and ways to skip one, change
 * it or end it. */
export function SeriesDialog({ id, onClose }: { id: number; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [step, setStep] = useState<'look' | 'change' | 'end'>('look')
  const series = useQuery({ queryKey: ['downtimes', 'series', id], queryFn: ({ signal }) => api<Series>('GET', `/downtimes/series/${id}`, undefined, signal), meta: LIVE })
  const s = series.data
  const end = useMutation({
    mutationFn: () => api('POST', `/downtimes/series/${id}/end`),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: 'It does not come back' })
      await client.invalidateQueries()
      onClose()
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not end it', detail: e.message }),
  })
  if (s && step === 'change') return <DowntimeForm series={s} onClose={onClose} />
  if (s && step === 'end')
    return (
      <Modal
        open
        onClose={onClose}
        size="sm"
        title="End this recurring downtime?"
        footer={
          <>
            <Button onClick={() => setStep('look')}>Back</Button>
            <Button variant="danger" busy={end.isPending} onClick={() => end.mutate()}>
              End it
            </Button>
          </>
        }
      >
        <p className="text-sm">It does not come back.{s.active_id !== null && ' The one that goes on now stays until its end.'}</p>
      </Modal>
    )
  return (
    <Modal
      open
      onClose={onClose}
      title={s?.reason ?? 'Recurring downtime'}
      footer={
        <>
          {s?.can_change && s.state !== 'ended' && (
            <>
              <Button onClick={() => setStep('end')}>End…</Button>
              <Button onClick={() => setStep('change')}>Change</Button>
            </>
          )}
          <Button variant="primary" onClick={onClose}>
            Close
          </Button>
        </>
      }
    >
      {series.isError && !s && <ErrorState what="the downtime" error={series.error} onRetry={() => void series.refetch()} />}
      {s && (
        <div className="space-y-4 text-sm">
          <Facts
            rows={[
              ['State', <StateChip state={s.state} />],
              ['Repeats', <SeriesWhen of={s} />],
              ['Last day', s.last_day && <Time at={`${s.last_day}T12:00:00Z`} style="date" />],
              ['Applies to', s.targets.map((t) => t.name).join(', ')],
              ['Planned by', <>{s.by}, <Time at={s.created_at} /></>],
              ['Ended by', s.ended_by],
            ]}
          />
          {s.state !== 'ended' && <NextTimes of={s} />}
        </div>
      )}
    </Modal>
  )
}

/** The times it comes back in the next three months. */
function NextTimes({ of: s }: { of: Series }) {
  const client = useQueryClient()
  const toast = useToast()
  const span = useMemo(() => {
    const now = Date.now()
    return new URLSearchParams({ from: new Date(now).toISOString(), to: new Date(now + 99 * DAY).toISOString() }).toString()
  }, [])
  const times = useQuery({ queryKey: ['downtimes', 'calendar', span], queryFn: ({ signal }) => api<Calendar>('GET', `/downtimes/calendar?${span}`, undefined, signal), meta: LIVE })
  const skip = useMutation({
    mutationFn: ({ day, skipped }: { day: string; skipped: boolean }) => api('PUT', `/downtimes/series/${s.id}/days/${day}`, { skipped }),
    onSuccess: () => client.invalidateQueries(),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not change it', detail: e.message }),
  })
  const mine = times.data?.items.filter((t) => t.series_id === s.id && (t.state === 'upcoming' || t.state === 'canceled') && Date.parse(t.starts_at) > times.dataUpdatedAt)
  if (!mine?.length) return null
  return (
    <div>
      <h3 className="mb-1 text-muted">Next times</h3>
      <ScrollBox label="Next times">
        <ul className="divide-y divide-line/60">
          {mine.map((t) => {
            const skipped = t.state === 'canceled'
            return (
              <li key={t.series_day} className="flex min-h-10 items-center gap-3 pr-2">
                <span className={skipped ? 'text-muted line-through' : undefined}>
                  <When of={t} />
                </span>
                {skipped && <span className="text-muted">Skipped</span>}
                {s.can_change && t.series_day && (
                  <Button size="sm" variant="ghost" className="ml-auto" disabled={skip.isPending} onClick={() => skip.mutate({ day: t.series_day ?? '', skipped: !skipped })}>
                    {skipped ? 'Take back' : 'Skip'}
                  </Button>
                )}
              </li>
            )
          })}
        </ul>
      </ScrollBox>
    </div>
  )
}
