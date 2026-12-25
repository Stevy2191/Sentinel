import { Chip } from '../ui/Chip'
import type { PortState as State } from './ports'

const SHOWN = { up: ['ok', '✓ Up'], down: ['plain', '▽ Down'], off: ['plain', '– Off'], gone: ['plain', '✕ Gone'] } as const

/** Down is not red: most ports without a cable are. Problems say when it matters. */
export function PortState({ state }: { state: State }) {
  const [kind, text] = SHOWN[state]
  return <Chip kind={kind}>{text}</Chip>
}
