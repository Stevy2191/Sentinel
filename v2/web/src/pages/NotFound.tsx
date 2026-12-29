import { Link } from 'react-router'
import { usePageTitle } from '../app/page-title'
import { EmptyState } from '../feedback/EmptyState'

/** A real 404 (#49). */
export function NotFound() {
  usePageTitle('Page not found')
  return (
    <EmptyState title="Page not found" joke="Or maybe this page is in a maintenance window." action={<Link to="/" className="text-sm text-brand hover:underline">Go to the start page</Link>}>
      There is no page at this address. Check the link, or pick a page from the list on the left.
    </EmptyState>
  )
}
