import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { CredentialEditor } from '../credentials/CredentialEditor'
import { detailsText, failing, kindLabel, usedByText, useCredentials, type Credential } from '../credentials/credentials'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { withParam } from '../list/address'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Time } from '../time/Time'
import { Button, type Column } from '../ui'

const FACETS: Facet<Credential>[] = [
  { key: 'kind', label: 'Kind', of: (c) => ({ key: c.kind, name: kindLabel(c.kind) }) },
  { key: 'works', label: 'Last try', of: (c) => (failing(c) ? { key: 'failed', name: 'Failed' } : c.last_worked ? { key: 'worked', name: 'Worked' } : { key: 'never', name: 'Never used' }) },
]
const SEARCH = (c: Credential) => [c.name, detailsText(c), ...c.used_by, ...c.folders.map((f) => f.name)]

/** The sign-ins Sentinel uses on devices. */
export function Credentials() {
  const credentials = useCredentials()
  const [params, setParams] = useSearchParams()
  const asked = params.get('credential')
  const adding = asked === 'new'
  const shown = adding ? undefined : credentials.data?.find((c) => String(c.id) === asked)
  const open = (credential: string) => void setParams(withParam('credential', credential), { flushSync: true })
  const editing = adding || shown !== undefined
  const columns: Column<Credential>[] = [
    {
      key: 'name',
      header: 'Name',
      sortValue: (c) => c.name,
      render: (c) => (
        <button type="button" aria-current={c.id === shown?.id || undefined} onClick={() => open(String(c.id))} className="text-left font-semibold [overflow-wrap:anywhere] hover:underline">
          {c.name}
        </button>
      ),
    },
    { key: 'kind', header: 'Kind', sortValue: (c) => kindLabel(c.kind), render: (c) => <span className="whitespace-nowrap">{kindLabel(c.kind)}</span> },
    { key: 'details', header: 'Details', sortValue: detailsText, render: (c) => <span className="break-words">{detailsText(c)}</span> },
    { key: 'used', header: 'Used by', sortValue: (c) => c.hosts, render: (c) => <span className="break-words">{usedByText(c)}</span> },
    {
      key: 'worked',
      header: 'Last success',
      sortValue: (c) => c.last_worked && Date.parse(c.last_worked.at),
      render: (c) => (
        <>
          {c.last_worked ? <Time at={c.last_worked.at} style="relative" /> : <span className="text-muted">Never</span>}
          {failing(c) && (
            <span className="ml-2 whitespace-nowrap text-warn">
              <span aria-hidden>▲</span> Last try failed
            </span>
          )}
        </>
      ),
    },
  ]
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
            <div className={editing ? 'shrink-0 md:h-72' : 'min-h-0 flex-1'}>
              <SiftedTable
                label="Credentials"
                columns={columns}
                rows={credentials.data}
                rowKey={(c) => String(c.id)}
                current={shown && String(shown.id)}
                facets={FACETS}
                search={SEARCH}
                placeholder="Name, user or folder"
                empty={<EmptyState title="No credentials yet">Sentinel needs one to read switches, UPSes and printers over SNMP.</EmptyState>}
              />
            </div>
          )}
          {editing && (
            <div className="min-h-0 flex-1 overflow-y-auto">
              <CredentialEditor key={shown?.id ?? 'new'} credential={shown} onSaved={(id) => open(String(id))} onGone={() => setParams(withParam('credential', null), { flushSync: true })} />
            </div>
          )}
        </>
      )}
    </div>
  )
}
