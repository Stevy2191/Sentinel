import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Time } from '../time/Time'
import { NewToken } from '../tokens/NewToken'
import { expiry, scopeName, type Token } from '../tokens/tokens'
import { Button, buttonClass } from '../ui'
import { Chip } from '../ui/Chip'
import { Confirm } from '../feedback/Confirm'

/** Keys for scripts: one's own, and everyone's for administrators. */
export function Tokens() {
  const { access } = useMe()
  const client = useQueryClient()
  const [now] = useState(() => Date.now())
  const [making, setMaking] = useState(false)
  const [ending, setEnding] = useState<Token | null>(null)
  const tokens = useQuery({ queryKey: ['tokens'], queryFn: ({ signal }) => api<Token[]>('GET', access.admin ? '/tokens?all=true' : '/tokens', undefined, signal) })
  const revoke = useMutation({
    mutationFn: (id: number) => api('DELETE', `/tokens/${id}`),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['tokens'] })
      setEnding(null)
    },
  })
  return (
    <div className="space-y-4">
      <PageHeader
        title="API tokens"
        detail={access.admin ? 'Keys for scripts: yours and everyone’s.' : 'Keys for your scripts.'}
        actions={
          <>
            <a className={buttonClass()} href="/api/v2/openapi.json" target="_blank" rel="noreferrer">
              API description
            </a>
            <Button variant="primary" onClick={() => setMaking(true)}>
              + New token
            </Button>
          </>
        }
      />
      {tokens.isError ? (
        <ErrorState error={tokens.error} what="the tokens" onRetry={() => void tokens.refetch()} />
      ) : tokens.isPending ? (
        <div className="h-64 animate-pulse rounded-xl bg-surface" />
      ) : tokens.data.length === 0 ? (
        <EmptyState title="No tokens yet">A token lets a script use Sentinel as you, such as a backup job that pauses a host.</EmptyState>
      ) : (
        <div className="overflow-x-auto rounded-xl border border-line bg-surface">
          <table className="w-full text-sm" aria-label="API tokens">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-2 pl-5 pr-3 font-medium">Name</th>
                {access.admin && <th className="px-3 py-2 font-medium">Owner</th>}
                <th className="px-3 py-2 font-medium">May</th>
                <th className="px-3 py-2 font-medium">Made</th>
                <th className="px-3 py-2 font-medium">Last used</th>
                <th className="px-3 py-2 font-medium">Works until</th>
                <th className="py-2 pr-5">
                  <span className="sr-only">Revoke</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {tokens.data.map((t) => {
                const left = expiry(t, now)
                return (
                  <tr key={t.id} className="border-b border-line/60 last:border-0">
                    <td className="py-2.5 pl-5 pr-3">
                      <span className="font-semibold">{t.name}</span>
                      <span className="block font-mono text-xs text-muted">{t.prefix}…</span>
                    </td>
                    {access.admin && <td className="px-3 py-2.5">{t.username}</td>}
                    <td className="px-3 py-2.5">{scopeName(t.scope)}</td>
                    <td className="px-3 py-2.5">
                      <Time at={t.created_at} />
                    </td>
                    <td className="px-3 py-2.5">
                      {t.last_used_at ? <Time at={t.last_used_at} style="relative" /> : <span className="text-muted">Never</span>}
                      {t.last_used_ip && <span className="block font-mono text-xs text-muted">{t.last_used_ip}</span>}
                    </td>
                    <td className="px-3 py-2.5">
                      <Time at={t.expires_at} /> {left.kind !== 'ok' && <Chip kind={left.kind === 'soon' ? 'warn' : 'plain'}>{left.text}</Chip>}
                    </td>
                    <td className="py-2 pr-5 text-right">
                      {t.active && (
                        <Button size="sm" aria-label={`Revoke ${t.name}`} onClick={() => setEnding(t)}>
                          Revoke
                        </Button>
                      )}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {making && <NewToken onClose={() => setMaking(false)} />}
      {ending && (
        <Confirm title={`Revoke ${ending.name}?`} action="Revoke" busy={revoke.isPending} error={revoke.error} onConfirm={() => revoke.mutate(ending.id)} onClose={() => setEnding(null)}>
          Whatever uses it stops working at once. This cannot be undone.
        </Confirm>
      )}
    </div>
  )
}
