import { Link } from 'react-router'
import { Time } from '../time/Time'
import { cx } from '../ui'
import type { Host } from './host'
import type { HostToolset } from './host-tools'

/** What came of the last thing that was run. */
export function ToolResult({ host, tools: { run, result }, className }: { host: Host; tools: HostToolset; className?: string }) {
  return (
    <div aria-live="polite" className={cx('empty:hidden', className)}>
      {run.isPending && <p className="text-sm text-muted">{run.variables === 'traceroute' ? 'Following the path. This can take ten seconds.' : 'Working…'}</p>}
      {run.isError && <p className="rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">{run.error.message}</p>}
      {result && (
        <div className="rounded-md border border-line bg-surface px-4 py-3">
          <p className="flex items-baseline justify-between gap-3 text-sm">
            <strong className="font-semibold">{result.title}</strong>
            <span className="text-xs text-muted">
              {result.tool && (
                <Link to={`/tools/network?${new URLSearchParams({ tool: result.tool, target: host.name })}`} className="mr-3 text-brand hover:underline">
                  Open in Network tools
                </Link>
              )}
              <Time at={result.at} style="clock" />
            </span>
          </p>
          <pre className="mt-1 overflow-x-auto whitespace-pre-wrap font-mono text-xs">{result.lines.join('\n')}</pre>
        </div>
      )}
    </div>
  )
}
