import { Chip } from '../ui/Chip'
import { OUTCOMES, type Outcome } from './plan'

const KIND = { new: 'ok', existing: 'plain', waiting: 'brand', out: 'warn' } as const

export function OutcomeChip({ outcome }: { outcome: Outcome }) {
  return <Chip kind={KIND[outcome]}>{OUTCOMES[outcome]}</Chip>
}
