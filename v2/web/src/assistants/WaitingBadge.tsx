import { useAssistants } from './assistants'

/** In the menu: how many plans of AI assistants wait for a yes. Only an
 * administrator can say yes, so only they have it. */
export function WaitingBadge() {
  const waiting = useAssistants(30_000).data?.waiting ?? 0
  if (waiting === 0) return null
  return (
    <span className="rounded bg-warn/15 px-1.5 text-xs font-semibold leading-[1.125rem] text-warn tabular-nums">
      {waiting}
      <span className="sr-only"> waiting for your yes</span>
    </span>
  )
}
