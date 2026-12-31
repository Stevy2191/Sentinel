import { COPY_WORDS, type CopyState } from './configs'

const LOOKS: Record<CopyState, { icon: string; color: string }> = {
  ok: { icon: '✓', color: 'text-ok' },
  running: { icon: '…', color: 'text-brand' },
  waiting: { icon: '○', color: 'text-muted' },
  first_by_hand: { icon: '○', color: 'text-warn' },
  failing: { icon: '▲', color: 'text-warn' },
  key_changed: { icon: '✕', color: 'text-crit' },
  no_sign_in: { icon: '○', color: 'text-muted' },
  off: { icon: '○', color: 'text-muted' },
}

export function CopyBadge({ state, title }: { state: CopyState; title?: string }) {
  const look = LOOKS[state]
  return (
    <span title={title} className={`whitespace-nowrap font-medium ${look.color}`}>
      <span aria-hidden>{look.icon}</span> {COPY_WORDS[state]}
    </span>
  )
}
