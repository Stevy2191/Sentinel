import { createBrowserRouter, type RouteObject } from 'react-router'
import { SessionGate } from '../auth/SessionGate'
import { Loading } from '../feedback/Loading'
import { ComingSoon } from '../pages/ComingSoon'
import { NotFound } from '../pages/NotFound'
import { RouteError } from '../pages/RouteError'
import { lazyPage } from './lazy-page'
import { PAGES, type PageHandle } from './pages'
import { Shell } from './Shell'

const pages: RouteObject[] = PAGES.map(({ load, ...rest }) => ({
  path: rest.path,
  handle: { page: rest } satisfies PageHandle,
  errorElement: <RouteError />,
  ...(load ? { lazy: lazyPage(load) } : { element: <ComingSoon /> }),
}))

export const router = createBrowserRouter([
  {
    errorElement: <RouteError />,
    hydrateFallbackElement: <Loading full />,
    children: [
      { path: '/login', lazy: lazyPage(async () => (await import('../pages/SignIn')).SignIn) },
      { path: '/sign-in/microsoft', lazy: lazyPage(async () => (await import('../pages/MicrosoftReturn')).MicrosoftReturn) },
      { path: '/setup', lazy: lazyPage(async () => (await import('../pages/Setup')).Setup) },
      { path: '/forgot-password', lazy: lazyPage(async () => (await import('../pages/ForgotPassword')).ForgotPassword) },
      { path: '/reset-password', lazy: lazyPage(async () => (await import('../pages/ResetPassword')).ResetPassword) },
      { path: '/acknowledge', lazy: lazyPage(async () => (await import('../pages/Acknowledge')).Acknowledge) },
      { path: '/invite', lazy: lazyPage(async () => (await import('../pages/Invitation')).Invitation) },
      {
        element: <SessionGate />,
        children: [
          { path: '/new-password', lazy: lazyPage(async () => (await import('../pages/RequiredPassword')).RequiredPassword) },
          { path: '/connect-assistant', lazy: lazyPage(async () => (await import('../pages/ConnectAssistant')).ConnectAssistant) },
          { path: '/tv', errorElement: <RouteError />, lazy: lazyPage(async () => (await import('../pages/Tv')).Tv) },
          { path: '/tv/map', errorElement: <RouteError />, lazy: lazyPage(async () => (await import('../pages/TvMap')).TvMap) },
          { element: <Shell />, children: [...pages, { path: '*', element: <NotFound /> }] },
        ],
      },
    ],
  },
])
