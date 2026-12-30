import { useState } from 'react'
import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { homeLine } from '../feedback/fun'
import { Loading } from '../feedback/Loading'
import { useFun } from '../prefs/prefs'
import { Time } from '../time/Time'
import { Button, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import { copyText } from '../ui/copy'
import { Result } from './Result'
import { asText, isEmpty, ranFrom, saidIn, TOOL_NAMES, useRun, useStop, type Run } from './tools'

const STATUS: Record<Run['status'], [Parameters<typeof Chip>[0]['kind'], string]> = {
  running: ['brand', '● Running'],
  done: ['ok', '✓ Finished'],
  stopped: ['plain', '■ Stopped'],
  failed: ['crit', '✕ Failed'],
  interrupted: ['warn', '▲ Interrupted'],
}

export function RunStatus({ status }: { status: Run['status'] }) {
  const [kind, text] = STATUS[status]
  return <Chip kind={kind}>{text}</Chip>
}

/** A run: what it found, while it goes on and after. */
export function RunView({ id, onAgain }: { id: number; onAgain: (run: Run) => void }) {
  const details = useRun(id)
  const stop = useStop()
  const toast = useToast()
  const fun = useFun()
  const [copying, setCopying] = useState(false)
  if (!details.data) return details.isError ? <ErrorState error={details.error} what="the run" onRetry={() => void details.refetch()} /> : <Loading />
  const { run, found, hosts } = details.data
  const home = fun && run.status === 'done' && homeLine(run.target)
  const copy = async () => {
    setCopying(true)
    const done = await copyText(asText(details.data))
    setCopying(false)
    toast.push(done ? { kind: 'success', title: 'Copied' } : { kind: 'error', title: 'Your browser did not allow copying' })
  }
  return (
    <section aria-label="Result" className="flex min-h-80 flex-1 flex-col overflow-hidden rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-5 py-3 text-sm">
        <RunStatus status={run.status} />
        <span className="min-w-0 break-words">
          {TOOL_NAMES[run.tool]} <strong className="font-semibold">{run.host ? <Link to={`/hosts/${run.host.id}`} className="hover:underline">{run.host.name}</Link> : run.target}</strong>
          {run.address && run.address !== run.target && <span className="text-muted"> {run.address}</span>}
        </span>
        <span className="text-muted">
          <Time at={run.started_at} /> from {run.from?.host_id ? <><Link to={`/hosts/${run.from.host_id}`} className="hover:underline">{run.from.name}</Link>{run.from.address && ` (${run.from.address})`}</> : ranFrom(run)}{run.mine ? run.from?.own && ', signed in as you' : `, by ${run.by}${run.from?.own ? ' with their own credential' : ''}`}
        </span>
        <span className="ml-auto flex gap-2">
          {run.status === 'running' ? (
            <Button size="sm" busy={stop.isPending} onClick={() => stop.mutate(run.id)}>
              Stop
            </Button>
          ) : (
            <>
              <Button size="sm" busy={copying} onClick={() => void copy()}>
                Copy as text
              </Button>
              <Button size="sm" onClick={() => onAgain(run)}>
                Run again
              </Button>
            </>
          )}
        </span>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {run.error && <p className="mx-5 mt-4 rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">{run.error}</p>}
        {run.status === 'interrupted' && <p className="px-5 pt-4 text-sm text-muted">Sentinel was stopped while this ran.</p>}
        {found && !(run.status === 'failed' && isEmpty(found)) && <Result run={run} found={found} hosts={hosts} />}
        {home && <p className="px-5 pb-4 text-sm italic text-muted">{home}</p>}
        {saidIn(found) && run.from && (
          <details key={run.status} open={run.status === 'failed'} className="px-5 py-4 text-sm">
            <summary className="cursor-pointer text-muted">What {run.from.name} answered</summary>
            <pre className="mt-3 overflow-x-auto rounded-md border border-line bg-bg p-3 font-mono text-xs leading-relaxed">{saidIn(found)}</pre>
          </details>
        )}
      </div>
    </section>
  )
}
