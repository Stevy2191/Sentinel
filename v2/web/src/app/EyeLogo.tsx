import { useEffect, useRef } from 'react'
import '../auth/watching-eye.css'
import { calmEye } from './calm-eye'

/** The eye of the sign-in page as a small logo, drawn a little larger in its tower. `alive` lets it move, calmly. */
export function EyeLogo({ alive }: { alive: boolean }) {
  const logo = useRef<HTMLSpanElement>(null)
  useEffect(() => (alive && logo.current ? calmEye(logo.current) : undefined), [alive])
  return (
    <span ref={logo} aria-hidden="true" data-testid="eye-logo" className="watching-eye eye-logo">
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
