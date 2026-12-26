import type { CopyState } from './configs'

const LOOKS: Record<CopyState, { icon: string; word: string; color: string }> = {
  ok: { icon: '✓', word: 'Backed up', color: 'text-ok' },
  running: { icon: '…', word: 'Running', color: 'text-brand' },
  waiting: { icon: '○', word: 'Waiting', color: 'text-muted' },
  first_by_hand: { icon: '○', word: 'Start by hand', color: 'text-warn' },
  failing: { icon: '▲', word: 'Failed', color: 'text-warn' },
  key_changed: { icon: '✕', word: 'Identity changed', color: 'text-crit' },
  no_sign_in: { icon: '○', word: 'No sign-in', color: 'text-muted' },
  off: { icon: '○', word: 'Off', color: 'text-muted' },
}

export function CopyBadge({ state, title }: { state: CopyState; title?: string }) {
  const look = LOOKS[state]
  return (
    <span title={title} className={`whitespace-nowrap font-medium ${look.color}`}>
      <span aria-hidden>{look.icon}</span> {look.word}
    </span>
  )
}
