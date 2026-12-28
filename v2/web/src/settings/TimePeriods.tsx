import { useState } from 'react'
import { createPortal } from 'react-dom'
import { ErrorState } from '../feedback/ErrorState'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'
import { PeriodDialog } from './PeriodDialog'
import { periodText, useTimePeriods, type TimePeriod } from './time-periods'

/** Named hours that alerts use. */
export function TimePeriods() {
  const periods = useTimePeriods()
  const [editing, setEditing] = useState<TimePeriod | 'new' | null>(null)
  return (
    <Card
      title="Time periods"
      actions={
        <Button size="sm" onClick={() => setEditing('new')}>
          + Time period
        </Button>
      }
    >
      {periods.isError && <ErrorState error={periods.error} what="the time periods" onRetry={() => void periods.refetch()} />}
      <ul className="md:max-h-96 divide-y divide-line/60 overflow-y-auto text-sm" aria-label="Time periods">
        {periods.data?.map((p) => (
          <li key={p.id} className="flex items-center gap-3 py-2.5">
            <div className="min-w-0 flex-1 break-words">
              <span className="font-medium">{p.name}</span> {p.now && p.built_in !== 'always' && <Chip kind="ok">Now</Chip>}
              <span className="block text-muted">{periodText(p, periods.data)}</span>
            </div>
            {p.built_in !== 'always' && (
              <Button size="sm" aria-label={`Edit ${p.name}`} onClick={() => setEditing(p)}>
                Edit
              </Button>
            )}
          </li>
        ))}
      </ul>
      {/* Outside the page's own form, which its events would save. */}
      {editing &&
        periods.data &&
        createPortal(
          <div onSubmit={(e) => e.stopPropagation()}>
            <PeriodDialog period={editing === 'new' ? undefined : editing} all={periods.data} onClose={() => setEditing(null)} />
          </div>,
          document.body,
        )}
    </Card>
  )
}
