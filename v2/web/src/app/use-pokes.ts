import { useRef } from 'react'
import { pokeLine } from '../feedback/fun'
import { useFun } from '../prefs/prefs'
import { useToast } from '../ui'

const ENOUGH = 5
const WITHIN_MS = 3000

/** Five quick clicks on the eye in the logo, and it glares and says
 * something. True when it does. */
export function usePokes(): () => boolean {
  const fun = useFun()
  const toast = useToast()
  const at = useRef<number[]>([])
  return () => {
    const now = Date.now()
    at.current = [...at.current.filter((t) => now - t < WITHIN_MS), now]
    if (at.current.length < ENOUGH) return false
    at.current = []
    const title = pokeLine()
    if (!fun || !title) return false
    toast.push({ kind: 'info', title })
    return true
  }
}
