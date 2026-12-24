import { createElement, type ComponentType } from 'react'
import { ErrorState } from '../feedback/ErrorState'
import { checkForUpdate, reload } from '../update/update'

/** A route's `lazy` that never fails: React Router shows an empty window
 * when one does. What says so instead stays until the tab is loaded again,
 * because browsers may not fetch a missing file twice. */
export const lazyPage = (load: () => Promise<ComponentType>) => async (): Promise<{ Component: ComponentType }> => {
  try {
    return { Component: await load() }
  } catch (error) {
    await checkForUpdate()
    return { Component: () => createElement(ErrorState, { error, what: 'this page', onRetry: reload }) }
  }
}
