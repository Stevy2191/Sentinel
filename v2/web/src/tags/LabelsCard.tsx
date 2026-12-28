import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { Card } from '../ui'

interface LabelKey {
  key: string
  automatic: boolean
  set_when: string | null
  hosts: number
  values: string[]
}

/** Every label key in use, and the facts Sentinel will fill in itself. */
export function LabelsCard() {
  const keys = useQuery({ queryKey: ['labels'], queryFn: ({ signal }) => api<LabelKey[]>('GET', '/labels', undefined, signal) })
  // Yours first; what Sentinel detects needs no attention.
  const list = [...(keys.data ?? [])].sort((a, b) => Number(a.automatic) - Number(b.automatic) || a.key.localeCompare(b.key))
  return (
    <Card title="Labels" detail="key:value notes, set on a host's page">
      {keys.isPending ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : keys.isError ? (
        <p className="text-sm text-muted">The labels could not be loaded: {keys.error.message}</p>
      ) : (
        <div className="md:max-h-96 overflow-auto">
          <table className="w-full text-sm" aria-label="Labels">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-2 pr-3 font-medium">Label</th>
                <th className="py-2 pr-3 font-medium">Set by</th>
                <th className="py-2 font-medium">Hosts</th>
              </tr>
            </thead>
            <tbody>
              {list.map((l) => (
                <tr key={l.key} className="border-b border-line/60 last:border-0">
                  <td className="break-words py-2 pr-3">
                    <span className="font-mono text-xs">{l.key}</span>
                    {l.values.length > 0 && (
                      <span className="ml-2 text-muted">
                        {l.values.slice(0, 4).join(', ')}
                        {l.values.length > 4 && ', …'}
                      </span>
                    )}
                  </td>
                  <td className="py-2 pr-3 text-muted">{l.automatic ? `Sentinel: ${l.set_when ?? 'detected'}` : 'You'}</td>
                  <td className="py-2 tabular-nums">
                    {l.hosts === 0 ? (
                      <span className="text-muted">0</span>
                    ) : (
                      <Link to={`/hosts?q=${encodeURIComponent(`${l.key}:`)}`} aria-label={`${l.hosts} with ${l.key}`} className="text-brand hover:underline">
                        {l.hosts}
                      </Link>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}
