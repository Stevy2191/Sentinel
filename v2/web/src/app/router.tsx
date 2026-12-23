import { createBrowserRouter, type RouteObject } from 'react-router'
import { SessionGate } from '../auth/SessionGate'
import { Loading } from '../feedback/Loading'
import { ComingSoon } from '../pages/ComingSoon'
import { NotFound } from '../pages/NotFound'
import { RouteError } from '../pages/RouteError'
import { SignedOut } from '../pages/SignedOut'
import { PAGES, type PageHandle } from './pages'
import { Shell } from './Shell'

const pages: RouteObject[] = PAGES.map(({ load, ...rest }) => ({
  path: rest.path,
  handle: { page: rest } satisfies PageHandle,
  errorElement: <RouteError />,
  ...(load ? { lazy: async () => ({ Component: await load() }) } : { element: <ComingSoon /> }),
}))

export const router = createBrowserRouter([
  {
    errorElement: <RouteError />,
    hydrateFallbackElement: <Loading full />,
    children: [
      { path: '/login', element: <SignedOut /> },
      { path: '/setup', element: <SignedOut /> },
      {
        element: <SessionGate />,
        children: [{ element: <Shell />, children: [...pages, { path: '*', element: <NotFound /> }] }],
      },
    ],
  },
])
