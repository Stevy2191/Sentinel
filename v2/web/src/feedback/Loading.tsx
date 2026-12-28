import { useEffect, useState } from 'react'
import { useFun } from '../prefs/prefs'
import { cx } from '../ui'
import { loadingLine } from './fun'

/** Something is loading. Nothing shows for the first moment, so quick loads
 * don't flash. Tables and cards show their own skeletons instead. */
export function Loading({ full }: { full?: boolean }) {
  const fun = useFun()
  const [visible, setVisible] = useState(false)
  const [line] = useState(() => loadingLine())
  useEffect(() => {
    const t = setTimeout(() => setVisible(true), 300)
    return () => clearTimeout(t)
  }, [])
  return (
    <div role="status" className={cx('flex items-center justify-center gap-3 text-sm text-muted', full ? 'h-full' : 'py-16')}>
      {visible && (
        <>
          <span className="h-4 w-4 animate-spin rounded-full border-2 border-brand border-r-transparent" aria-hidden />
          {fun ? line : 'Loading…'}
        </>
      )}
    </div>
  )
}
