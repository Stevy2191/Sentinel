import { useEffect, useState } from 'react'
import { EyeLogo } from '../app/EyeLogo'
import { useFun } from '../prefs/prefs'
import { konami } from './fun'
import './night-watch.css'

const LASTS_MS = 9000

/** The Konami code: the tower rises over the page and its light sweeps past.
 * Nothing can be clicked on it, and it leaves by itself. */
export function NightWatch() {
  const fun = useFun()
  const [on, setOn] = useState(false)
  useEffect(() => {
    if (!fun) return
    const typed = konami()
    const press = (e: KeyboardEvent) => {
      if (e.repeat || !typed(e.key)) return
      // The last letter is a shortcut on some pages.
      e.preventDefault()
      e.stopPropagation()
      setOn(true)
    }
    document.addEventListener('keydown', press, true)
    return () => document.removeEventListener('keydown', press, true)
  }, [fun])
  useEffect(() => {
    if (!on) return
    const t = setTimeout(() => setOn(false), LASTS_MS)
    return () => clearTimeout(t)
  }, [on])
  if (!on || !fun) return null
  return (
    <div role="status" className="night-watch pointer-events-none fixed inset-0 z-40 overflow-hidden">
      <div aria-hidden className="night-watch-dark" />
      <div aria-hidden className="night-watch-beam" />
      <div className="night-watch-tower">
        <EyeLogo alive />
      </div>
      <p className="night-watch-words">The night watch has begun. Sleep well. The Eye does not.</p>
    </div>
  )
}
