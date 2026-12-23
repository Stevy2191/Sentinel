import { useContext, useEffect } from 'react'
import { MeContext } from '../auth/session'

/** The browser tab's title, with the server's name once signed in. */
export function usePageTitle(title: string): void {
  const server = useContext(MeContext)?.server.name ?? 'Sentinel'
  useEffect(() => {
    document.title = `${title} · ${server}`
    return () => {
      document.title = server
    }
  }, [title, server])
}
