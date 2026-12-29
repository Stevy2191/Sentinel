import type { ReactNode } from 'react'
import { useFun } from '../prefs/prefs'

/** Nothing here yet: says what would be here and how to get it (#50).
 * `joke`: a last line for those who have jokes on. */
export function EmptyState({ title, children, joke, action }: { title: string; children?: ReactNode; joke?: string; action?: ReactNode }) {
  const fun = useFun()
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-6 py-16 text-center">
      <h2 className="text-lg font-semibold">{title}</h2>
      {children && <div className="max-w-md text-sm text-muted">{children}</div>}
      {fun && joke && <p className="max-w-md text-sm italic text-muted">{joke}</p>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  )
}
