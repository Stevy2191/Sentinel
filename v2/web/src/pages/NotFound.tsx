import { Link } from 'react-router'
import { usePageTitle } from '../app/page-title'
import { EmptyState } from '../feedback/EmptyState'
import { useFun } from '../prefs/prefs'

/** A real 404 (#49). */
export function NotFound() {
  usePageTitle('Page not found')
  const fun = useFun()
  return (
    <EmptyState title="Page not found" action={<Link to="/" className="text-sm text-brand hover:underline">Go to the start page</Link>}>
      <p>There is no page at this address. Check the link, or pick a page from the list on the left.</p>
      {fun && <p className="mt-2 italic">Or maybe this page is in a maintenance window.</p>}
    </EmptyState>
  )
}
