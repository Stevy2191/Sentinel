import { Link } from 'react-router'
import { useCurrentPage } from '../app/current-page'
import { PageHeader } from '../app/PageHeader'
import { EmptyState } from '../feedback/EmptyState'

/** Holds a page's place in the shell until it is built. */
export function ComingSoon() {
  const page = useCurrentPage()
  return (
    <>
      <PageHeader title={page?.title ?? 'Sentinel'} />
      <EmptyState title="This page is still being built" action={<Link to="/" className="text-sm text-brand hover:underline">Back to the start page</Link>}>
        It arrives in a later build of Sentinel 2.
      </EmptyState>
    </>
  )
}
