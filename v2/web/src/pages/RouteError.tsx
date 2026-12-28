import { useRouteError } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'

/** A page crashed. One whose code could not be loaded is `lazyPage`'s. */
export function RouteError() {
  const error = useRouteError()
  return <ErrorState error={error} what="this page" onRetry={() => window.location.reload()} />
}
