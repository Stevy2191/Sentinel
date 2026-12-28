import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { CredentialEditor } from '../credentials/CredentialEditor'
import { detailsText, failing, kindLabel, usedByText, useCredentials } from '../credentials/credentials'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { Button, STICKY_HEAD, cx } from '../ui'

/** The sign-ins Sentinel uses on devices. */
export function Credentials() {
  const credentials = useCredentials()
  const [params, setParams] = useSearchParams()
  const asked = params.get('credential')
  const adding = asked === 'new'
  const shown = adding ? undefined : credentials.data?.find((c) => String(c.id) === asked)
  const open = (credential: string) => void setParams({ credential }, { flushSync: true })
  const editing = adding || shown !== undefined
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Credentials"
        detail="Stored encrypted. Secrets are never shown again after saving."
        actions={
          <Button variant="primary" onClick={() => open('new')}>
            + Credential
          </Button>
        }
      />
      {credentials.isError && !credentials.data ? (
        <ErrorState error={credentials.error} what="the credentials" onRetry={() => void credentials.refetch()} />
      ) : credentials.isPending ? (
        <div className="min-h-40 flex-1 animate-pulse rounded-xl bg-surface" />
      ) : (
        <>
          {(credentials.data.length > 0 || !editing) && (
            <div className={cx('overflow-auto rounded-xl border border-line bg-surface', editing ? 'md:max-h-72 shrink-0' : 'min-h-0 flex-1')}>
              {credentials.data.length === 0 ? (
                <EmptyState title="No credentials yet">Sentinel needs one to read switches, UPSes and printers over SNMP.</EmptyState>
              ) : (
                <table className="w-full text-sm" aria-label="Credentials">
                  <thead className={STICKY_HEAD}>
                    <tr>
                      <th className="py-2 pl-5 pr-3 font-medium">Name</th>
                      <th className="px-3 py-2 font-medium">Kind</th>
                      <th className="px-3 py-2 font-medium">Details</th>
                      <th className="px-3 py-2 font-medium">Used by</th>
                      <th className="px-3 py-2 font-medium">Last success</th>
                    </tr>
                  </thead>
                  <tbody>
                    {credentials.data.map((c) => (
                      <tr key={c.id} className={cx('border-b border-line/60', c.id === shown?.id && 'bg-raised')}>
                        <td className="py-2.5 pl-5 pr-3">
                          <button type="button" aria-current={c.id === shown?.id || undefined} onClick={() => open(String(c.id))} className="text-left font-semibold [overflow-wrap:anywhere] hover:underline">
                            {c.name}
                          </button>
                        </td>
                        <td className="whitespace-nowrap px-3 py-2.5">{kindLabel(c.kind)}</td>
                        <td className="break-words px-3 py-2.5">{detailsText(c)}</td>
                        <td className="break-words px-3 py-2.5">{usedByText(c)}</td>
                        <td className="px-3 py-2.5">
                          {c.last_worked ? <Time at={c.last_worked.at} style="relative" /> : <span className="text-muted">Never</span>}
                          {failing(c) && (
                            <span className="ml-2 whitespace-nowrap text-warn">
                              <span aria-hidden>▲</span> Last try failed
                            </span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          )}
          {editing && (
            <div className="min-h-0 flex-1 overflow-y-auto">
              <CredentialEditor key={shown?.id ?? 'new'} credential={shown} onSaved={(id) => open(String(id))} onGone={() => setParams({}, { flushSync: true })} />
            </div>
          )}
        </>
      )}
    </div>
  )
}
