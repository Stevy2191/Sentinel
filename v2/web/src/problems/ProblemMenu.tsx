import { useMutation } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useTicketState } from '../tickets/desk'
import { MENU_ITEM, Popover, useToast } from '../ui'
import type { Problem, ProblemAction } from './problems'

interface Item {
  label: string
  run: () => void
  disabled?: boolean
}

/** What is done less often with a problem, in groups. */
export function ProblemMenu({ problem: p, onPick }: { problem: Problem; onPick: (action: ProblemAction | 'downtime') => void }) {
  const go = useNavigate()
  const toast = useToast()
  const mayReport = can(useMe(), 'reports.manage')
  const ticket = useTicketState(p.id).data
  const report = useMutation({
    mutationFn: () => api<{ id: number }>('POST', '/reports', { problems: [p.id] }),
    onSuccess: ({ id }) => void go(`/reports/${id}`),
    onError: (e) => toast.push({ kind: 'error', title: 'The report could not be made', detail: e.message }),
  })
  const open = !p.closed_at
  const pick = (label: string, action: ProblemAction | 'downtime'): Item => ({ label, run: () => onPick(action) })
  const groups: Array<{ name: string; items: Item[] }> = [
    {
      name: 'Problem',
      items: open
        ? [
            ...(p.acknowledged ? [pick('Take back acknowledgement', 'unacknowledge')] : []),
            pick('Change severity', 'severity'),
            ...(p.manual_close ? [pick('Close', 'close')] : []),
          ]
        : [],
    },
    { name: 'Keep quiet', items: open ? [p.suppressed_until ? pick('Stop suppressing', 'unsuppress') : pick('Suppress', 'suppress'), pick('Plan downtime', 'downtime')] : [] },
    { name: 'Ticket', items: [...(ticket?.can_open ? [pick('Open ticket', 'open_ticket')] : []), pick(p.ticket ? 'Edit ticket' : 'Link existing ticket', 'ticket')] },
    { name: 'Report', items: mayReport ? [{ label: 'Make a report', run: () => report.mutate(), disabled: report.isPending }] : [] },
  ]
  return (
    <Popover label="More" title="More to do with this problem" align="left">
      {(close) => (
        <div className="grid gap-2">
          {groups
            .filter((g) => g.items.length > 0)
            .map((g) => (
              <section key={g.name} aria-label={g.name}>
                <h2 className="px-3 pb-0.5 pt-1 text-xs font-semibold text-muted">{g.name}</h2>
                <ul>
                  {g.items.map((i) => (
                    <li key={i.label}>
                      <button
                        type="button"
                        className={MENU_ITEM}
                        disabled={i.disabled}
                        onClick={() => {
                          close()
                          i.run()
                        }}
                      >
                        {i.label}
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
            ))}
        </div>
      )}
    </Popover>
  )
}
