import { cx } from '../ui'
import { TONES, type Tone } from './states'

const LOOKS: Record<string, { icon: string; word: string; tone: Tone }> = {
  disaster: { icon: '✕', word: 'Disaster', tone: 'crit' },
  high: { icon: '✕', word: 'High', tone: 'crit' },
  average: { icon: '▲', word: 'Average', tone: 'warn' },
  warning: { icon: '▲', word: 'Warning', tone: 'warn' },
  information: { icon: 'i', word: 'Information', tone: 'muted' },
}

/** How bad a problem is, as icon, word and color. */
export function SeverityBadge({ severity }: { severity: string }) {
  const look = LOOKS[severity] ?? { icon: '?', word: severity, tone: 'muted' as const }
  return (
    <span className={cx('inline-flex items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[look.tone])}>
      <span aria-hidden>{look.icon}</span>
      {look.word}
    </span>
  )
}
