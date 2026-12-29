import { Button } from '../ui'
import { othersText, useElsewhere, useMonitor, type Changed } from './monitor'

/** What turning a service off did, with a way back and the same for the other
 * servers that have it. */
export function MonitorNote({ host, changed, onChange }: { host: number; changed: Changed; onChange: (c: Changed | null) => void }) {
  const { name, warned, others } = changed
  const monitor = useMonitor(host)
  const more = useElsewhere(host, name).data?.hosts ?? []
  const everywhere = () => monitor.mutate({ name, on: false, hosts: more }, { onSuccess: () => onChange({ ...changed, others: more }) })
  const undo = () => monitor.mutate({ name, on: true, hosts: [host, ...others] }, { onSuccess: () => onChange(null) })
  return (
    <div className="mb-3 flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border border-line bg-raised px-4 py-2 text-sm">
      <p role="status" className="min-w-0 break-words">
        <span className="font-mono text-xs">{name}</span> is not monitored any more on this server{others.length > 0 && ` and ${othersText(others.length)}`}.{warned && ' The warning about it ends within a minute.'}
      </p>
      <div className="ml-auto flex flex-wrap gap-2">
        {others.length === 0 && more.length > 0 && (
          <Button size="sm" disabled={monitor.isPending} onClick={everywhere}>
            Turn off on {othersText(more.length)} too
          </Button>
        )}
        <Button size="sm" disabled={monitor.isPending} onClick={undo}>
          Undo
        </Button>
      </div>
    </div>
  )
}
