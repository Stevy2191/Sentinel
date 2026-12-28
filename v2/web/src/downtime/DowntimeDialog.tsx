import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { Facts } from '../problems/Facts'
import { Time } from '../time/Time'
import { Button, Modal, ScrollBox, useToast } from '../ui'
import type { Downtime } from './downtime'
import { DowntimeForm } from './DowntimeForm'
import { SeriesDialog } from './SeriesDialog'
import { StateChip } from './StateChip'
import { When } from './When'

interface Place {
  host: { id: number; name: string }
  /** Empty: the host with all its services. */
  service: string
}

/** One downtime: what it covers, and ways to change or end it. */
export function DowntimeDialog({ of: d, onClose }: { of: Downtime; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [step, setStep] = useState<'look' | 'change' | 'end' | 'series'>('look')
  const places = useQuery({ queryKey: ['downtimes', d.id, 'hosts'], queryFn: ({ signal }) => api<Place[]>('GET', `/downtimes/${d.id}/hosts`, undefined, signal), meta: LIVE })
  const begun = d.state === 'active'
  const end = useMutation({
    mutationFn: () => api('POST', `/downtimes/${d.id}/end`),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: begun ? 'Downtime ended' : 'Downtime canceled' })
      await client.invalidateQueries()
      onClose()
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not end it', detail: e.message }),
  })
  if (step === 'series' && d.series_id !== null) return <SeriesDialog id={d.series_id} onClose={onClose} />
  if (step === 'change') return <DowntimeForm of={d} onClose={onClose} />
  if (step === 'end')
    return (
      <Modal
        open
        onClose={onClose}
        size="sm"
        title={begun ? 'End this downtime now?' : d.series_id === null ? 'Cancel this downtime?' : 'Skip this time?'}
        footer={
          <>
            <Button onClick={() => setStep('look')}>Back</Button>
            <Button variant="danger" busy={end.isPending} onClick={() => end.mutate()}>
              {begun ? 'End it now' : d.series_id === null ? 'Cancel the downtime' : 'Skip it'}
            </Button>
          </>
        }
      >
        <p className="text-sm">{begun ? 'People are told about problems that are still open.' : 'Alerts will go out as usual.'}</p>
      </Modal>
    )
  return (
    <Modal
      open
      onClose={onClose}
      title={d.reason}
      footer={
        <>
          {d.can_change && (d.state === 'active' || d.state === 'upcoming') && (
            <>
              <Button onClick={() => setStep('end')}>{begun ? 'End now' : d.series_id === null ? 'Cancel downtime' : 'Skip this time'}</Button>
              <Button onClick={() => setStep('change')}>Change</Button>
            </>
          )}
          <Button variant="primary" onClick={onClose}>
            Close
          </Button>
        </>
      }
    >
      <div className="space-y-4 text-sm">
        <Facts
          rows={[
            ['State', <StateChip state={d.state} />],
            ['When', <When of={d} />],
            [
              'Comes back',
              d.series_id !== null && (
                <button type="button" onClick={() => setStep('series')} className="text-brand hover:underline">
                  Show the recurring downtime
                </button>
              ),
            ],
            ['Applies to', d.targets.map((t) => t.name).join(', ')],
            ['Planned by', <>{d.by}, <Time at={d.created_at} /></>],
            [d.state === 'canceled' ? 'Canceled by' : 'Ended early by', d.ended_by],
          ]}
        />
        {places.data && places.data.length > 0 && (
          <div>
            <h3 className="mb-1 text-muted">Hosts and services</h3>
            <ScrollBox label="Hosts and services">
              <ul className="space-y-1.5">
                {places.data.map((p) => (
                  <li key={`${p.host.id}/${p.service}`}>
                    <Link to={`/hosts/${p.host.id}`} className="break-words text-brand hover:underline">
                      {p.host.name}
                    </Link>
                    {p.service && `: ${p.service}`}
                  </li>
                ))}
              </ul>
            </ScrollBox>
          </div>
        )}
      </div>
    </Modal>
  )
}
