import { Time } from '../time/Time'
import type { Server } from './server'

/** Over everything that the agent said, once it says nothing any more. */
export function OldValues({ server }: { server: Server }) {
  return (
    <p className="mb-4 rounded-xl border border-line bg-surface px-5 py-3 text-sm">
      <span aria-hidden className="text-warn">▲ </span>
      <strong className="font-semibold">These values are old.</strong> The agent reported last <Time at={server.last_seen_at} style="relative" />, and nothing below is newer than that.
    </p>
  )
}
