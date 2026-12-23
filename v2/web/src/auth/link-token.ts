import { useEffect, useState } from 'react'

/** The token of an emailed link (`/invite#token=...`), taken out of the
 * address at once so it does not stay in the history or get shared. */
export function useLinkToken(): string {
  const [token] = useState(() => new URLSearchParams(window.location.hash.slice(1)).get('token') ?? '')
  useEffect(() => {
    if (window.location.hash) window.history.replaceState(window.history.state, '', window.location.pathname)
  }, [])
  return token
}
