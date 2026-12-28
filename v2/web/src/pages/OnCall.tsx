import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useActions } from '../alerts/actions'
import { useNames } from '../alerts/names'
import { PageHeader } from '../app/PageHeader'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { ErrorState } from '../feedback/ErrorState'
import { HowAlertsGo } from '../oncall/HowAlertsGo'
import { useOnCall } from '../oncall/on-call'
import { Rotations } from '../oncall/Rotations'
import { WatchCard } from '../oncall/WatchCard'
import { WhosOnWhat } from '../oncall/WhosOnWhat'
import { useTimePeriods } from '../settings/time-periods'
import { Button } from '../ui'
import { Chip } from '../ui/Chip'
import { useUserGroups } from '../users/user-groups'

/** Who gets alerts now: the groups, or one of each while on-call is on. */
export function OnCall() {
  const client = useQueryClient()
  const guard = useStepUp()
  const onCall = useOnCall()
  const groups = useUserGroups()
  const periods = useTimePeriods()
  const actions = useActions()
  const names = useNames()
  const [asking, setAsking] = useState(false)
  const on = onCall.data?.enabled ?? false
  const turn = useMutation({
    mutationFn: () => guard(() => api('PUT', '/settings', { changes: { 'on_call.enabled': !on } })),
    onSuccess: async () => {
      await Promise.all([client.invalidateQueries({ queryKey: ['on-call'] }), client.invalidateQueries({ queryKey: ['settings'] })])
      setAsking(false)
    },
  })
  const failed = [onCall, groups, periods, actions].find((q) => q.isError && !q.data)
  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="On-call"
        detail={onCall.data && <Chip kind={on ? 'ok' : 'plain'}>{on ? '✓ On' : 'Off'}</Chip>}
        actions={
          onCall.data && (
            <Button variant={on ? undefined : 'primary'} onClick={() => setAsking(true)}>
              {on ? 'Turn off on-call' : 'Turn on on-call'}
            </Button>
          )
        }
      />
      {failed ? (
        <ErrorState error={failed.error} what="on-call" onRetry={() => void Promise.all([onCall.refetch(), groups.refetch(), periods.refetch(), actions.refetch()])} />
      ) : (
        onCall.data &&
        groups.data &&
        periods.data &&
        actions.data && (
          <>
            <HowAlertsGo groups={groups.data} periods={periods.data} actions={actions.data} names={names} />
            <div className="grid items-start gap-5 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
              <WhosOnWhat />
              <WatchCard />
            </div>
            <Rotations onCall={onCall.data} groups={groups.data} />
          </>
        )
      )}
      {asking && (
        <Confirm title={on ? 'Turn off on-call?' : 'Turn on on-call?'} action={on ? 'Turn off' : 'Turn on'} danger={false} busy={turn.isPending} error={turn.error} onConfirm={() => turn.mutate()} onClose={() => setAsking(false)}>
          {on ? 'Alerts for “whoever is on call” go to the whole group. The rotations stay.' : 'Alerts for “whoever is on call” go to one person at a time. Other alerts stay the same.'}
        </Confirm>
      )}
    </div>
  )
}
