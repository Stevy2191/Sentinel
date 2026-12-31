import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { bytes } from '../system/health'
import { Time } from '../time/Time'
import { Button, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { HOLDS, REASON, type Backup } from './backups'

interface Props {
  backups: Backup[]
  loading: boolean
  /** Something runs: nothing else can be restored. */
  busy: boolean
  onRestore: (b: Backup) => void
}

const FACETS: Facet<Backup>[] = [
  { key: 'kind', label: 'Kind', none: 'Cannot be read', of: (b) => b.about && { key: b.about.reason, name: REASON[b.about.reason] } },
  { key: 'holds', label: 'Holds', none: 'Not known', of: (b) => b.about && { key: b.about.contents, name: HOLDS[b.about.contents] } },
  { key: 'verified', label: 'Verified', of: (b) => (!b.tried ? { key: 'no', name: 'Not yet' } : b.tried.error === null ? { key: 'yes', name: 'Yes' } : { key: 'failed', name: 'Failed' }) },
]
const SEARCH = (b: Backup) => [b.name, b.about?.sentinel, b.about && new Date(b.about.made_at * 1000).toLocaleString('en-US', { dateStyle: 'long' })]
const NEWEST = { key: 'made', dir: 'desc' } as const

export function BackupTable({ backups, loading, busy, onRestore }: Props) {
  const download = useMutation({
    // Asks for the second step here: the browser fetches the file itself and
    // could only show the refusal.
    mutationFn: (name: string) => api<Backup>('GET', `/backups/${name}`),
    onSuccess: (b) => window.location.assign(`/api/v2/backups/${b.name}/file`),
  })
  const columns: Column<Backup>[] = [
    { key: 'made', header: 'Backup', sortValue: (b) => b.about?.made_at ?? 0, render: (b) => (b.about ? <Time at={b.about.made_at} style="full" /> : <span className="break-all">{b.name}</span>) },
    { key: 'kind', header: 'Kind', sortValue: (b) => (b.about ? REASON[b.about.reason] : 'Cannot be read') },
    { key: 'holds', header: 'Holds', sortValue: (b) => (b.about ? HOLDS[b.about.contents] : '') },
    { key: 'size', header: 'Size', align: 'right', sortValue: (b) => b.bytes, render: (b) => bytes(b.bytes) },
    { key: 'schema', header: 'Version / schema', sortValue: (b) => b.about?.schema ?? 0, render: (b) => b.about && `${b.about.sentinel} / ${b.about.schema}` },
    {
      key: 'verified',
      header: 'Verified',
      sortValue: (b) => (b.tried && !b.tried.error ? b.tried.at : 0),
      render: (b) =>
        b.tried &&
        (b.tried.error === null ? (
          <Chip kind="ok">
            ✓ <Time at={b.tried.at} style="date" />
          </Chip>
        ) : (
          <span title={b.tried.error}>
            <Chip kind="crit">✕ Failed</Chip>
          </span>
        )),
    },
    {
      key: 'actions',
      header: '',
      align: 'right',
      render: (b) => {
        const made = b.about ? new Date(b.about.made_at * 1000).toISOString() : b.name
        return (
          <div className="flex items-center justify-end gap-2 whitespace-nowrap">
            <Button size="sm" variant="ghost" aria-label={`Download ${made}`} busy={download.isPending && download.variables === b.name} onClick={() => download.mutate(b.name)}>
              Download
            </Button>
            {b.about?.fit === 'ready' && (
              <Button size="sm" aria-label={`Restore ${made}`} disabled={busy} onClick={() => onRestore(b)}>
                Restore…
              </Button>
            )}
            {b.about?.fit === 'other_key' && <span className="text-muted">Other backup key</span>}
            {b.about?.fit === 'newer' && <span className="text-muted">Newer Sentinel</span>}
          </div>
        )
      },
    },
  ]
  return (
    <>
      <FormError error={download.error} />
      <div className="min-h-64 flex-1">
        <SiftedTable label="Backups" facets={FACETS} search={SEARCH} placeholder="Date or version" columns={columns} rows={backups} rowKey={(b) => b.name} usual={NEWEST} loading={loading} empty="No backups yet." />
      </div>
    </>
  )
}
