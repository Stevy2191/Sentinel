import { useLocation, useNavigate } from 'react-router'
import { Button } from '../ui'

/** To the page you came from, as you left it. A page opened by its address
 * (a link in an alert, a bookmark) has none: `up` is the page it belongs to. */
export function BackButton({ up }: { up?: string }) {
  const navigate = useNavigate()
  // Rendered again on every move; the router numbers the pages of this tab.
  useLocation()
  const came = ((window.history.state as { idx?: number } | null)?.idx ?? 0) > 0
  if (!came && up === undefined) return null
  return (
    <Button
      size="sm"
      // Replaces when going up, or Back there would return here.
      onClick={() => void (came ? navigate(-1) : navigate(up ?? '/', { replace: true }))}
    >
      <span aria-hidden>←</span>
      <span className="max-sm:sr-only">Back</span>
    </Button>
  )
}
