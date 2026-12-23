import { Link, useMatches } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import type { PageHandle } from '../app/pages'
import { EmptyState } from '../feedback/EmptyState'

/** Holds a page's place in the shell until it is built. */
export function ComingSoon() {
  const page = useMatches()
    .map((m) => (m.handle as PageHandle | undefined)?.page)
    .filter(Boolean)
    .pop()
  return (
    <>
      <PageHeader title={page?.title ?? 'Sentinel'} />
      <EmptyState title="This page is still being built" action={<Link to="/" className="text-sm text-brand hover:underline">Back to the start page</Link>}>
        It arrives in a later build of Sentinel 2.
      </EmptyState>
    </>
  )
}
