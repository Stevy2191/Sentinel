import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { HEARTBEAT, type SystemHealth } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'
import { SettingSecret } from './fields'
import type { SettingsForm } from './form'

const ADDRESS = 'heartbeat.url'

/** The address outside that is told every minute that Sentinel is well. */
export function HeartbeatCard({ form }: { form: SettingsForm }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const isSet = form.setting(ADDRESS)?.set ?? false
  const health = useQuery({ queryKey: ['system-health'], queryFn: ({ signal }) => api<SystemHealth>('GET', '/system/health', undefined, signal), enabled: isSet, refetchInterval: 15_000 })
  const refresh = () => client.invalidateQueries({ queryKey: ['system-health'] })
  const send = useMutation({ mutationFn: () => api('POST', '/system/heartbeat'), onSettled: refresh })
  const stop = useMutation({
    mutationFn: () => guard(() => api('PUT', '/settings', { changes: { [ADDRESS]: null } })),
    onSuccess: () => {
      send.reset()
      return Promise.all([client.invalidateQueries({ queryKey: ['settings'] }), refresh()])
    },
  })
  const beat = health.data?.heartbeat
  return (
    <Card
      title="Who watches Sentinel?"
      actions={
        isSet ? (
          <div className="flex gap-2">
            <Button size="sm" busy={send.isPending} onClick={() => send.mutate()}>
              Send one now
            </Button>
            <Button size="sm" variant="ghost" busy={stop.isPending} disabled={!form.setting(ADDRESS)?.editable} onClick={() => stop.mutate()}>
              Turn off
            </Button>
          </div>
        ) : undefined
      }
    >
      <SettingSecret form={form} of={ADDRESS} label="Address to call every minute" help="From a service outside, such as Healthchecks or Uptime Kuma. It raises the alarm when the calls stop." />
      {isSet && beat && beat.state !== 'off' && (
        <p className="mt-3 text-sm">
          <Chip kind={HEARTBEAT[beat.state].kind}>
            {HEARTBEAT[beat.state].icon} {HEARTBEAT[beat.state].name}
          </Chip>{' '}
          {beat.error ??
            (beat.last_sent && (
              <>
                Last one <Time at={beat.last_sent} style="relative" />
              </>
            ))}
        </p>
      )}
      <FormError error={stop.error} />
    </Card>
  )
}
