import { reload, useUpdated } from './update'

/** In the top bar: offers to load the new version after an update. It stays
 * until the page is loaded again, and never does that by itself. */
export function UpdateNotice() {
  const updated = useUpdated()
  return (
    <div role="status" aria-label="Updates" className={updated ? 'flex shrink-0 items-center gap-1.5 whitespace-nowrap text-sm' : 'hidden'}>
      {updated && (
        <>
          <span>
            <span className="hidden md:inline">Sentinel was </span>
            <span className="max-md:capitalize">updated.</span>
          </span>
          <button type="button" onClick={reload} title="Loads this page again. Save what you are typing first." className="font-medium text-brand hover:underline">
            Reload
          </button>
        </>
      )}
    </div>
  )
}
