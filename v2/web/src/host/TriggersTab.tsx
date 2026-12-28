import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { SeverityBadge } from '../status/SeverityBadge'
import { TONES, type Tone } from '../status/states'
import { Time } from '../time/Time'
import { Button, Card, cx } from '../ui'
import { TriggerDialog } from './TriggerDialog'
import type { Trigger } from './triggers'

function look(t: Trigger): { icon: string; word: string; tone: Tone } {
  if (!t.enabled) return { icon: '⊘', word: 'OFF', tone: 'muted' }
  if (!t.status) return { icon: '…', word: 'PENDING', tone: 'muted' }
  if (t.status.firing) return { icon: '✕', word: 'FIRING', tone: 'crit' }
  if (t.status.unknown) return { icon: '?', word: 'UNKNOWN', tone: 'unkn' }
  return { icon: '✓', word: 'QUIET', tone: 'ok' }
}

interface TriggersTabProps {
  host: number
  services: string[]
  /** Only those shown under this service, and nothing when it has none. */
  only?: string
}

/** Expressions that open a problem while they are true. */
export function TriggersTab({ host, services, only }: TriggersTabProps) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [open, setOpen] = useState<Trigger | 'new' | null>(null)
  const triggers = useQuery({
    queryKey: ['host', host, 'triggers'],
    queryFn: ({ signal }) => api<Trigger[]>('GET', `/hosts/${host}/triggers`, undefined, signal),
    meta: LIVE,
    // Looked at every 30 s; what they saw is no change that is announced.
    refetchInterval: 30_000,
  })
  const list = triggers.data?.filter((t) => only === undefined || t.service === only)
  if (only !== undefined && !list?.length) return null
  if (triggers.isPending) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  if (!list) return <ErrorState error={triggers.error} what="the triggers" onRetry={() => void triggers.refetch()} />
  const add = mayEdit && only === undefined && (
    <Button variant="primary" onClick={() => setOpen('new')}>
      Add trigger
    </Button>
  )
  return (
    <>
      {list.length === 0 ? (
        <EmptyState title="No triggers yet" action={add}>
          Most checks only need the thresholds they have. A trigger is for what those cannot say, such as slow for 15 minutes, or full within a week.
        </EmptyState>
      ) : (
        <Card title="Triggers" detail="a problem is open while one is firing" actions={add}>
          <ul className="divide-y divide-line/60" aria-label="Triggers">
            {list.map((t) => {
              const l = look(t)
              return (
                <li key={t.id} className="flex flex-wrap items-start gap-x-3 gap-y-1 py-3 text-sm">
                  <span className={cx('inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[l.tone])}>
                    <span aria-hidden>{l.icon}</span>
                    {l.word}
                  </span>
                  <div className="min-w-0 flex-1 basis-64 space-y-1">
                    <p className="flex flex-wrap items-baseline gap-x-3">
                      <strong className="font-semibold">{t.name}</strong>
                      <SeverityBadge severity={t.severity} />
                      <span className="text-muted">
                        {t.service && only === undefined && `under ${t.service} · `}
                        {t.status?.since && t.enabled && (
                          <>
                            since <Time at={t.status.since} />
                          </>
                        )}
                      </span>
                    </p>
                    <p>
                      <code className="break-words text-xs">{t.expression}</code>
                      {t.recovery && (
                        <>
                          <span className="text-muted"> until </span>
                          <code className="break-words text-xs">{t.recovery}</code>
                        </>
                      )}
                    </p>
                    {t.enabled && t.status?.output && <p className="break-words text-muted">{t.status.output}</p>}
                  </div>
                  {mayEdit && (
                    <Button size="sm" aria-label={`Change ${t.name}`} onClick={() => setOpen(t)}>
                      Change
                    </Button>
                  )}
                </li>
              )
            })}
          </ul>
        </Card>
      )}
      {open && <TriggerDialog host={host} services={services} trigger={open === 'new' ? undefined : open} onClose={() => setOpen(null)} />}
    </>
  )
}
