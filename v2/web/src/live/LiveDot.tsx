import { cx } from '../ui'
import { useLive } from './live'

/** In the top bar: whether what is on screen keeps itself up to date. */
export function LiveDot() {
  const live = useLive() !== 'waiting'
  return (
    <span
      role="status"
      title={live ? 'This page updates by itself' : 'Connecting for live updates. Until then, lists load again every 30 seconds.'}
      className={cx('hidden items-center gap-1.5 text-sm sm:flex', live ? 'text-muted' : 'text-warn')}
    >
      <span aria-hidden className={cx('h-2 w-2 rounded-full', live ? 'bg-ok' : 'animate-pulse border border-warn')} />
      {live ? 'Live' : 'Connecting…'}
    </span>
  )
}
