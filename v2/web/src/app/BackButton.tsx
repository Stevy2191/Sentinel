import { useLayoutEffect } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { Button } from '../ui'
import { noteTrail, placeNow, readTrail, stepsBack } from './trail'

interface BackButtonProps {
  /** The page is in the menu: the way back ends here, so no button. */
  menu: boolean
  /** The page this one belongs to, for one opened by its address (a link in an
   * alert, a bookmark): there is nothing to go back to. */
  up?: string
}

/** To the page you came from, as you left it, up to a page of the menu. */
export function BackButton({ menu, up }: BackButtonProps) {
  const navigate = useNavigate()
  const { pathname, key } = useLocation()
  useLayoutEffect(() => noteTrail(placeNow(), pathname), [pathname, key])
  const steps = menu ? 0 : stepsBack(readTrail(), placeNow(), pathname)
  if (menu || (steps === 0 && up === undefined)) return null
  return (
    <Button
      size="sm"
      // Replaces when going up, or Back there would return here.
      onClick={() => void (steps > 0 ? navigate(-steps) : navigate(up ?? '/', { replace: true }))}
    >
      <span aria-hidden>←</span>
      <span className="max-sm:sr-only">Back</span>
    </Button>
  )
}
