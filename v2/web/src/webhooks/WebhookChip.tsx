import { Chip } from '../ui/Chip'
import { webhookState, type Webhook } from './webhooks'

export function WebhookChip({ webhook }: { webhook: Webhook }) {
  const { kind, icon, word } = webhookState(webhook)
  return (
    <Chip kind={kind}>
      <span aria-hidden>{icon}</span> {word}
    </Chip>
  )
}
