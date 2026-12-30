import { Link } from 'react-router'
import { helpPath } from '../help/data'
import { reload, useUpdated } from '../update/update'
import { Time } from '../time/Time'
import { Button } from '../ui'
import { Chip } from '../ui/Chip'
import { type Progress, STEPS } from './about'

/** How far an update is, and what became of it. `away`: Sentinel does not answer. */
export function UpdateSteps({ progress: p, away }: { progress: Progress; away: boolean }) {
  const updated = useUpdated()
  if (p.step === 'failed')
    return (
      <div role="alert" className="mb-4 space-y-1 text-sm">
        <p>
          <Chip kind="crit">✕ The update failed</Chip> <Time at={p.at} style="relative" />
        </p>
        <p>{p.error}</p>
      </div>
    )
  if (p.step === 'updated')
    return (
      <div role="status" className="mb-4 flex flex-wrap items-center gap-3 text-sm">
        <Chip kind="ok">✓ Sentinel was updated</Chip>
        <Time at={p.at} style="relative" />
        {updated && (
          <Button size="sm" onClick={reload}>
            Reload this page
          </Button>
        )}
      </div>
    )
  const now = away ? 2 : STEPS.findIndex(([step]) => step === p.step)
  return (
    <div role="status">
      <p className="font-semibold">Updating Sentinel</p>
      <p className="mt-1 text-sm text-muted">Nothing is checked while Sentinel restarts. Agents keep what they measure and send it afterward.</p>
      <ol className="mt-3 text-sm">
        {STEPS.map(([step, name, detail], i) => (
          <li key={step} aria-current={i === now ? 'step' : undefined} className="flex items-center gap-3 border-t border-line/60 py-2.5">
            <span className="flex w-4 shrink-0 justify-center">
              {i < now ? (
                <span className="font-semibold text-ok" aria-label="Done">
                  ✓
                </span>
              ) : i === now ? (
                <span className="h-4 w-4 animate-spin rounded-full border-2 border-brand border-r-transparent" aria-hidden />
              ) : (
                <span className="text-muted" aria-hidden>
                  ○
                </span>
              )}
            </span>
            <span className={i > now ? 'text-muted' : 'font-medium'}>{name}</span>
            {i === now && <span className="text-muted">{detail}</span>}
          </li>
        ))}
      </ol>
      <p className="mt-3 text-sm text-muted">
        If it does not come back,{' '}
        <Link to={helpPath('restore', 'go-back-to-the-version-before-an-update')} className="text-brand hover:underline">
          Help says how to go back
        </Link>
        .
      </p>
    </div>
  )
}
