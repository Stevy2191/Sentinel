/** The page asks on; when the server is back, it asks to sign in. */
export function Restoring() {
  return (
    <div role="status" className="flex flex-1 flex-col items-center justify-center gap-4 text-center">
      <span className="h-8 w-8 animate-spin rounded-full border-4 border-brand border-r-transparent" aria-hidden />
      <p className="text-lg font-semibold">Restoring…</p>
      <p className="text-sm text-muted">Sentinel starts again by itself. Then sign in.</p>
    </div>
  )
}
