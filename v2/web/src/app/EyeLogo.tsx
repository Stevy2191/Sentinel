import { useEffect, useRef, useState } from 'react'
import '../auth/watching-eye.css'
import { calmEye } from './calm-eye'

/** The eye of the sign-in page as a small logo, drawn a little larger in its
 * tower. `alive` lets it move, calmly. `onPoke` says whether it has had enough. */
export function EyeLogo({ alive, onPoke }: { alive: boolean; onPoke?: () => boolean }) {
  const logo = useRef<HTMLSpanElement>(null)
  useEffect(() => (alive && logo.current ? calmEye(logo.current) : undefined), [alive])
  const [angry, setAngry] = useState(false)
  useEffect(() => {
    if (!angry) return
    const t = setTimeout(() => setAngry(false), 1500)
    return () => clearTimeout(t)
  }, [angry])
  return (
    <span ref={logo} aria-hidden="true" data-testid="eye-logo" data-mood={angry ? 'angry' : undefined} onClick={() => onPoke?.() && setAngry(true)} className="watching-eye eye-logo">
      <img src="/eye-tower.webp" alt="" />
      <span className="eye-logo-face">
        <span className="watching-eye-fire">
          <img data-part="fire" src="/eye-fire.webp" alt="" />
        </span>
        <span data-part="gaze" className="watching-eye-gaze">
          <img data-part="lid" src="/eye-iris.webp" alt="" />
        </span>
      </span>
    </span>
  )
}
