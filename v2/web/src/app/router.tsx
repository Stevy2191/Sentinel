import { createBrowserRouter, type RouteObject } from 'react-router'
import { SessionGate } from '../auth/SessionGate'
import { Loading } from '../feedback/Loading'
import { ComingSoon } from '../pages/ComingSoon'
import { NotFound } from '../pages/NotFound'
import { RouteError } from '../pages/RouteError'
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
      { path: '/login', lazy: async () => ({ Component: (await import('../pages/SignIn')).SignIn }) },
      { path: '/sign-in/microsoft', lazy: async () => ({ Component: (await import('../pages/MicrosoftReturn')).MicrosoftReturn }) },
      { path: '/setup', lazy: async () => ({ Component: (await import('../pages/Setup')).Setup }) },
      { path: '/forgot-password', lazy: async () => ({ Component: (await import('../pages/ForgotPassword')).ForgotPassword }) },
      { path: '/reset-password', lazy: async () => ({ Component: (await import('../pages/ResetPassword')).ResetPassword }) },
      { path: '/acknowledge', lazy: async () => ({ Component: (await import('../pages/Acknowledge')).Acknowledge }) },
      { path: '/invite', lazy: async () => ({ Component: (await import('../pages/Invitation')).Invitation }) },
      {
        element: <SessionGate />,
        children: [
          { path: '/new-password', lazy: async () => ({ Component: (await import('../pages/RequiredPassword')).RequiredPassword }) },
          { path: '/tv', errorElement: <RouteError />, lazy: async () => ({ Component: (await import('../pages/Tv')).Tv }) },
          { element: <Shell />, children: [...pages, { path: '*', element: <NotFound /> }] },
        ],
      },
    ],
  },
])
