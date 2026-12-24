import { Link } from 'react-router'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { HEARTBEAT, type SystemHealth } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'

/** Whether someone outside notices when Sentinel itself is down. */
export function WatchCard() {
  const client = useQueryClient()
  const health = useQuery({ queryKey: ['system-health'], queryFn: ({ signal }) => api<SystemHealth>('GET', '/system/health', undefined, signal), refetchInterval: 15_000 })
  const send = useMutation({ mutationFn: () => api('POST', '/system/heartbeat'), onSettled: () => client.invalidateQueries({ queryKey: ['system-health'] }) })
  const beat = health.data?.heartbeat
  return (
    <Card
      title="Who watches Sentinel?"
      detail={
        beat && (
          <Chip kind={HEARTBEAT[beat.state].kind}>
            {HEARTBEAT[beat.state].icon} {HEARTBEAT[beat.state].name}
          </Chip>
        )
      }
    >
      {beat && (
        <div className="space-y-3 text-sm">
          {beat.state === 'off' ? (
            <p className="text-muted">When Sentinel is down, it cannot tell anyone. A service outside can.</p>
          ) : (
            <p>{beat.error ?? (beat.last_sent ? <>Last heartbeat <Time at={beat.last_sent} style="relative" /></> : 'The first heartbeat goes out within a minute.')}</p>
          )}
          <div className="flex items-center gap-3">
            {beat.state !== 'off' && (
              <Button size="sm" busy={send.isPending} onClick={() => send.mutate()}>
                Send one now
              </Button>
            )}
            <Link to="/admin/settings" className="text-brand hover:underline">
              {beat.state === 'off' ? 'Set it up' : 'Settings'}
            </Link>
          </div>
        </div>
      )}
      <FormError error={send.error} />
    </Card>
  )
}
