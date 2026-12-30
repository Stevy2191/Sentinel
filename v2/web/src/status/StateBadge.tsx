import { cx } from '../ui'
import { SERVICE_STATES, TONES, hostLook, type HostState, type ServiceState } from './states'
import type { ServiceCounts } from './types'

type StateBadgeProps = ({ of: 'host'; state: HostState; services?: ServiceCounts } | { of: 'service'; state: ServiceState }) & {
  /** Not confirmed by another check yet. */
  soft?: boolean
}

/** A state as icon, word and color. */
export function StateBadge(props: StateBadgeProps) {
  const look = props.of === 'host' ? hostLook(props.state, props.services) : SERVICE_STATES[props.state]
  return (
    <span
      title={props.soft ? `${look.name}, checking again to be sure` : look.name}
      className={cx(
        'inline-flex items-center gap-1.5 whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium first-letter:uppercase',
        TONES[look.tone],
        props.soft && 'border border-dashed border-current',
      )}
    >
      <span aria-hidden>{look.icon}</span>
      {look.word}
      {props.soft && <span className="sr-only">(not confirmed yet)</span>}
    </span>
  )
}
