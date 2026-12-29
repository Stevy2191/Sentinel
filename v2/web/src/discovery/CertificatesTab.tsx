import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { EmptyState } from '../feedback/EmptyState'
import { DataTable, type DataColumn } from '../list/DataTable'
import { PAGE_SIZE } from '../list/list-state'
import { Time } from '../time/Time'
import { Button, cx, useToast } from '../ui'
import { count, inParts, useCertificates, type FoundCertificate } from './discovery'
import { daysLeft, daysText } from './certificate-days'

const NONE: ReadonlySet<number> = new Set()

/** The certificates that scans found, the one that ends first on top. */
export function CertificatesTab({ onScan }: { onScan: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [now] = useState(() => Date.now() / 1000)
  const found = useCertificates()
  const [picked, setPicked] = useState(NONE)
  const [page, setPage] = useState(1)
  const [errors, setErrors] = useState<ReadonlyMap<number, string>>(new Map())
  const [added, setAdded] = useState(0)
  const watch = useMutation({
    mutationFn: async (ids: number[]) => {
      const out = { added: 0, failed: [] as Array<{ id: number; error: string }> }
      for (const part of inParts(ids)) {
        const r = await api<typeof out>('POST', '/discovery/certificates/watch', { ids: part })
        out.added += r.added
        out.failed.push(...r.failed)
      }
      return out
    },
    onSuccess: (r) => {
      setAdded(r.added)
      setErrors(new Map(r.failed.map((f) => [f.id, f.error])))
      setPicked(new Set(r.failed.map((f) => f.id)))
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Not all of them are watched', detail: e.message }),
    onSettled: () => client.invalidateQueries(),
  })
  const all = found.data
  const shown = Math.min(page, Math.max(1, Math.ceil((all?.length ?? 0) / PAGE_SIZE)))
  const selected = all?.filter((c) => picked.has(c.id)) ?? []
  const columns: DataColumn<FoundCertificate>[] = [
    { key: 'at', header: 'Address', fixed: true, render: (c) => <span className="font-mono">{`${c.address}:${c.port}`}</span> },
    {
      key: 'host',
      header: 'Host',
      className: 'whitespace-nowrap',
      render: (c) =>
        c.host ? (
          <Link to={`/hosts/${c.host.id}`} className="font-medium text-brand hover:underline">
            {c.host.name}
          </Link>
        ) : (
          <span className="text-muted">—</span>
        ),
    },
    { key: 'for', header: 'For', render: (c) => <span title={c.names.join('\n') || undefined}>{c.subject || c.names[0] || <span className="text-muted">—</span>}</span> },
    { key: 'issuer', header: 'Issued by', render: (c) => (c.self_signed ? 'Itself' : c.issuer) },
    {
      key: 'ends',
      header: 'Ends',
      className: 'whitespace-nowrap',
      render: (c) => {
        const days = daysLeft(c.not_after, now)
        return (
          <span className={cx(days < 14 ? 'text-crit' : days < 30 && 'text-warn')} title={new Date(c.not_after * 1000).toLocaleString('en-US')}>
            {daysText(days)}
          </span>
        )
      },
    },
    {
      key: 'key',
      header: 'Key',
      className: 'whitespace-nowrap',
      render: (c) => (
        <span className={c.weak.length ? 'text-warn' : undefined} title={c.weak.join('\n') || undefined}>
          {c.key}
          {c.weak.length > 0 && ' (weak)'}
        </span>
      ),
    },
    {
      key: 'watched',
      header: 'Check',
      render: (c) => (
        <>
          {c.watched ? 'Watched' : <span className="text-muted">—</span>}
          {errors.has(c.id) && <span className="block whitespace-normal text-xs text-crit">{errors.get(c.id)}</span>}
        </>
      ),
    },
    { key: 'seen', header: 'Last seen', render: (c) => <Time at={c.last_seen} style="relative" /> },
  ]
  return (
    <DataTable
      label="Certificates"
      noun="certificates"
      columns={columns}
      hidden={[]}
      rows={all?.slice((shown - 1) * PAGE_SIZE, shown * PAGE_SIZE)}
      total={all?.length}
      rowKey={(c) => c.id}
      sort={null}
      onSort={() => {}}
      page={shown}
      onPage={setPage}
      error={found.error}
      onRetry={() => void found.refetch()}
      selection={{
        selected: new Set(selected.map((c) => c.id)),
        onChange: setPicked,
        nameOf: (id) => {
          const c = all?.find((x) => x.id === id)
          return c ? `${c.address}:${c.port}` : ''
        },
      }}
      actions={
        selected.length === 0 ? (
          added > 0 && <span role="status">{count(added, 'check was', 'checks were')} added</span>
        ) : (
          <>
            <span className="tabular-nums">{selected.length.toLocaleString('en-US')} selected</span>
            <Button size="sm" variant="ghost" onClick={() => setPicked(NONE)}>
              Unselect all
            </Button>
            <Button size="sm" variant="primary" busy={watch.isPending} onClick={() => watch.mutate(selected.map((c) => c.id))}>
              Watch {count(selected.length, 'certificate')}
            </Button>
          </>
        )
      }
      empty={
        <EmptyState title="No certificates yet" action={<Button onClick={onScan}>Scan subnets</Button>}>
          Check “Also look for certificates” in a scan.
        </EmptyState>
      }
    />
  )
}
