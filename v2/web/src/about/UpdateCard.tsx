import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { NEWEST_LINE } from '../feedback/fun'
import { helpPath } from '../help/data'
import { useFun } from '../prefs/prefs'
import { Time } from '../time/Time'
import { Button, Card, Checkbox } from '../ui'
import { Chip } from '../ui/Chip'
import { UpdateButton } from './UpdateButton'
import { UpdateSteps } from './UpdateSteps'
import { ABOUT, changesUrl, runs, short, type AboutSentinel, type Build, type Found } from './about'

/** So many changes are listed; GitHub has the rest. */
const LISTED = 8

/** Whether there is a newer Sentinel, and what is new in it. */
export function UpdateCard({ about, updates, away }: { about: AboutSentinel; updates: NonNullable<AboutSentinel['updates']>; away: boolean }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const fun = useFun()
  const refresh = () => client.invalidateQueries({ queryKey: ABOUT })
  const check = useMutation({ mutationFn: () => api<Found>('POST', '/system/updates/check'), onSuccess: refresh })
  const look = useMutation({
    mutationFn: (on: boolean) => guard(() => api('PUT', '/settings', { changes: { 'updates.look': on } })),
    onSuccess: () => Promise.all([refresh(), client.invalidateQueries({ queryKey: ['settings'] })]),
  })
  if (!about.build)
    return (
      <Card title="Updates">
        <p className="text-sm">Somebody built this Sentinel themselves, so it cannot be compared with the published one.</p>
      </Card>
    )
  const { progress } = updates
  if (progress && runs(progress))
    return (
      <Card title="Updates">
        <UpdateSteps progress={progress} away={away} />
      </Card>
    )
  return (
    <Card title="Updates">
      {progress && <UpdateSteps progress={progress} away={away} />}
      {updates.newer ? (
        <>
          <Newer mine={about.build} newer={updates.newer} />
          {updates.button !== null && <UpdateButton ready={updates.button} />}
        </>
      ) : updates.checked_at ? (
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <Chip kind="ok">✓ This is the newest Sentinel</Chip>
          {fun && <span className="text-sm italic text-muted">{NEWEST_LINE}</span>}
        </p>
      ) : (
        !updates.error &&
        !progress && <p className="text-sm">Sentinel has not looked for a newer version yet.</p>
      )}
      {updates.error && <p className="mt-3 text-sm text-warn">▲ The last look for a newer version failed. {updates.error}</p>}
      <div className="mt-4 flex flex-wrap items-center justify-between gap-x-6 gap-y-2 border-t border-line/60 pt-3 text-sm text-muted">
        <span className="flex flex-wrap items-center gap-2">
          {updates.checked_at && (
            <span>
              Checked <Time at={updates.checked_at} style="relative" />
            </span>
          )}
          <Button size="sm" busy={check.isPending} onClick={() => check.mutate()}>
            Check now
          </Button>
        </span>
        <Checkbox label="Look for updates once a day" checked={look.isPending ? look.variables : updates.look} disabled={look.isPending} onChange={(e) => look.mutate(e.target.checked)} />
      </div>
      <FormError error={check.error ?? look.error} />
    </Card>
  )
}

function Newer({ mine, newer }: { mine: Build; newer: NonNullable<Found['newer']> }) {
  const listed = newer.changes.slice(0, LISTED)
  const all = newer.more || newer.changes.length > LISTED ? 'All changes on GitHub' : 'More about them on GitHub'
  return (
    <>
      <Chip kind="brand">↑ Update available</Chip>
      <p className="mt-2 font-semibold">
        Build of <Time at={newer.build.at} /> <span className="font-mono text-xs font-normal text-muted">{short(newer.build)}</span>
      </p>
      {listed.length > 0 && (
        <>
          <h3 id="new" className="mt-4 text-sm font-medium">
            What is new
          </h3>
          <ul aria-labelledby="new" className="mt-1 divide-y divide-line/60 text-sm">
            {listed.map((c) => (
              <li key={c.commit} className="py-1.5 [overflow-wrap:anywhere]">
                {c.title}
              </li>
            ))}
          </ul>
        </>
      )}
      <p className="mt-2 flex flex-wrap gap-x-6 gap-y-1 text-sm">
        <a href={changesUrl(mine, newer.build)} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
          {all} ↗
        </a>
        <Link to={helpPath('install-with-docker-compose', 'updates')} className="text-brand hover:underline">
          How to update
        </Link>
      </p>
    </>
  )
}
