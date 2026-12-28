import { useEffect, useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import type { MfaStatus } from '../api/types'
import { FormError } from '../feedback/FormError'
import { Button } from '../ui'

/** Asks for the second step at Microsoft, in a window of its own, so that
 * what someone was doing here stays as it is. */
export function ConfirmWithMicrosoft({ primary, onDone }: { primary: boolean; onDone: () => void }) {
  const [waiting, setWaiting] = useState(false)
  const start = useMutation({
    mutationFn: async (tab: Window | null) => {
      try {
        const { url } = await api<{ url: string }>('POST', '/auth/microsoft/confirm')
        if (!tab) throw new Error('Your browser did not open a new window. Allow it for this site and try again.')
        tab.location.assign(url)
      } catch (e) {
        tab?.close()
        throw e
      }
    },
    onSuccess: () => setWaiting(true),
  })
  // The other window cannot tell us: pages at Microsoft and here are kept
  // apart by the browser. So the server is asked.
  useEffect(() => {
    if (!waiting) return
    let over = false
    const timer = setInterval(() => {
      void api<MfaStatus>('GET', '/auth/mfa')
        .then((m) => {
          if (!m.recent || over) return
          over = true
          onDone()
        })
        .catch(() => undefined)
    }, 1500)
    return () => {
      over = true
      clearInterval(timer)
    }
  }, [waiting, onDone])
  return (
    <div className="space-y-3">
      <FormError error={start.error} />
      <Button
        variant={primary ? 'primary' : undefined}
        autoFocus={primary}
        className="w-full"
        busy={start.isPending}
        // Only a click may open a window, so it opens before the answer is here.
        onClick={() => start.mutate(window.open('', '_blank', 'popup,width=520,height=680'))}
      >
        Confirm with Microsoft
      </Button>
      {waiting && (
        <p role="status" className="text-center text-sm text-muted">
          Waiting for you to finish in the other window…
        </p>
      )}
    </div>
  )
}
