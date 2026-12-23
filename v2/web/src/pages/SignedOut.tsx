import { usePageTitle } from '../app/page-title'
import { Logo } from '../app/Logo'

/** Stands in for the sign-in and setup pages until task E3. */
export function SignedOut() {
  usePageTitle('Sign in')
  return (
    <main className="flex h-full flex-col items-center justify-center gap-4 px-6 text-center">
      <Logo size={40} />
      <h1 className="text-lg font-semibold">You are not signed in</h1>
      <p className="max-w-sm text-sm text-muted">The sign-in page is still being built. Until then, sign in through the API.</p>
    </main>
  )
}
