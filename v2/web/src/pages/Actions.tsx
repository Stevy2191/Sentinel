import { useState } from 'react'
import { useSearchParams } from 'react-router'
import { ActionEditor } from '../alerts/ActionEditor'
import { aboutText, newAction, stepsText, useActions } from '../alerts/actions'
import { useChannels } from '../alerts/media'
import { useNames } from '../alerts/names'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { Button, cx } from '../ui'

/** Who is told what, when, and what happens if nobody responds. */
export function Actions() {
  const actions = useActions()
  const channels = useChannels()
  const names = useNames()
  const [params, setParams] = useSearchParams()
  const [replaying, setReplaying] = useState(false)
  const [blank] = useState(newAction)
  const asked = params.get('action')
  const open = (action: string) => void setParams({ action }, { flushSync: true })
  const adding = asked === 'new'
  const shown = adding ? null : (actions.data?.find((a) => String(a.id) === asked) ?? actions.data?.[0] ?? null)
  const failed = [actions, channels].find((q) => q.isError && !q.data)
  // Alerts that cannot get out are worth more than the finest action.
  const silent = channels.data?.every((c) => !c.enabled || c.not_ready) ? (channels.data.find((c) => c.enabled && c.not_ready)?.not_ready ?? 'Every channel is turned off.') : null
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Actions"
        actions={
          <>
            <Button disabled={!adding && !shown} onClick={() => setReplaying(true)}>
              Replay against a past problem
            </Button>
            <Button variant="primary" onClick={() => open('new')}>
              + Action
            </Button>
          </>
        }
      />
      {silent && (
        <p className="rounded-lg bg-warn/15 px-4 py-2.5 text-sm text-warn">
          <span aria-hidden>▲</span> Nobody is told of anything: {silent}
        </p>
      )}
      {failed ? (
        <ErrorState error={failed.error} what="the actions" onRetry={() => void Promise.all([actions.refetch(), channels.refetch()])} />
      ) : (
        actions.data &&
        channels.data && (
          <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-[17rem_minmax(0,1fr)]">
            <ul aria-label="Actions" className="min-h-0 space-y-1 overflow-y-auto rounded-xl border border-line bg-surface p-3">
              {adding && (
                <li aria-current className="rounded-lg bg-raised px-3 py-2 text-sm font-semibold">
                  New action
                </li>
              )}
              {actions.data.map((a) => (
                <li key={a.id}>
                  <button type="button" aria-current={a.id === shown?.id || undefined} onClick={() => open(String(a.id))} className={cx('w-full rounded-lg px-3 py-2 text-left text-sm hover:bg-raised', a.id === shown?.id && 'bg-raised', !a.enabled && 'text-muted')}>
                    <span className="block break-words font-semibold">
                      {a.name}
                      {!a.enabled && ' (disabled)'}
                    </span>
                    <span className="block break-words text-muted">{aboutText(a, names)}</span>
                    <span className="block break-words text-muted">{stepsText(a, names)}</span>
                  </button>
                </li>
              ))}
            </ul>
            <div className="min-h-0 overflow-y-auto">
              {(adding || shown) && <ActionEditor key={shown?.id ?? 'new'} action={shown} start={shown ?? blank} channels={channels.data} names={names} replaying={replaying} onReplayed={() => setReplaying(false)} onSaved={(a) => open(String(a.id))} onGone={() => setParams({})} />}
            </div>
          </div>
        )
      )}
    </div>
  )
}
