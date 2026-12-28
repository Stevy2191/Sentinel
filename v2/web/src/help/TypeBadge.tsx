import { cx } from '../ui'
import type { HelpArticle } from './types'

export function TypeBadge({ type }: { type: HelpArticle['type'] }) {
  return (
    <span className={cx('rounded-full px-2 py-0.5 text-xs', type === 'how-to' ? 'bg-brand/15 text-brand' : 'bg-raised text-muted')}>
      {type === 'how-to' ? 'How-to' : 'Reference'}
    </span>
  )
}
