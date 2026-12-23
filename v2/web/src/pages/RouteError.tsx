import { useRouteError } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'

/** A page crashed or its code could not be loaded (often right after an
 * upgrade: a reload fetches the new version). */
export function RouteError() {
  const error = useRouteError()
  return <ErrorState error={error} what="this page" onRetry={() => window.location.reload()} />
}
