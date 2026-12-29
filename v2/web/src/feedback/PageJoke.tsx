import { useState } from 'react'
import { useCurrentPage } from '../app/current-page'
import { useFun } from '../prefs/prefs'
import { pageLine } from './fun'

/** A joke beside a page's title, on some visits. It only takes room that is
 * left: where it does not fit whole, it wraps out of sight. */
export function PageJoke() {
  const fun = useFun()
  const path = useCurrentPage()?.path
  const [line] = useState(() => pageLine(path))
  if (!fun || !line) return null
  return (
    <div data-testid="page-joke" className="hidden h-5 min-w-0 flex-1 basis-0 flex-wrap overflow-hidden text-sm italic leading-5 text-muted lg:flex">
      <span aria-hidden className="h-5 w-px" />
      <p className="whitespace-nowrap">{line}</p>
    </div>
  )
}
