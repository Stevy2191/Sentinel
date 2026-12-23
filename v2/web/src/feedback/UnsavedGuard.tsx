import { useEffect } from 'react'
import { useBlocker } from 'react-router'
import { Button, Modal } from '../ui'

/**
 * Put one in a form and pass whether it has unsaved edits. Leaving the page
 * then asks first, in the page (#56). Closing the tab shows the browser's own
 * question, which is the only one it allows. `query`: what is after the `?`
 * picks the form, so changing that leaves it too.
 */
export function UnsavedGuard({ dirty, query = false }: { dirty: boolean; query?: boolean }) {
  const blocker = useBlocker(({ currentLocation, nextLocation }) => dirty && (currentLocation.pathname !== nextLocation.pathname || (query && currentLocation.search !== nextLocation.search)))

  useEffect(() => {
    if (!dirty) return
    const ask = (e: BeforeUnloadEvent) => e.preventDefault()
    window.addEventListener('beforeunload', ask)
    return () => window.removeEventListener('beforeunload', ask)
  }, [dirty])

  return (
    <Modal
      open={blocker.state === 'blocked'}
      onClose={() => blocker.reset?.()}
      title="Leave without saving?"
      size="sm"
      footer={
        <>
          <Button variant="danger" onClick={() => blocker.proceed?.()}>
            Leave
          </Button>
          <Button variant="primary" onClick={() => blocker.reset?.()}>
            Keep editing
          </Button>
        </>
      }
    >
      <p className="text-sm text-muted">Your changes on this page have not been saved.</p>
    </Modal>
  )
}
