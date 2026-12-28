import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Button, Card } from '../ui'

interface Guess {
  host_id: number
  host: string
  group_id: number
  group: string
  choice: string
  reason: string
}

/** Tags Sentinel was not sure about: take them or not. */
export function NeedsALook() {
  const mayEdit = can(useMe(), 'inventory.edit')
  const client = useQueryClient()
  const guesses = useQuery({ queryKey: ['tags', 'needs-a-look'], queryFn: ({ signal }) => api<Guess[]>('GET', '/tags/needs-a-look', undefined, signal) })
  const answer = useMutation({
    mutationFn: ({ items, accept }: { items: Guess[]; accept: boolean }) =>
      accept
        ? api('POST', '/tags/needs-a-look/accept', { items: items.map(({ host_id, group_id }) => ({ host_id, group_id })) })
        : Promise.all(items.map((g) => api('DELETE', `/tags/needs-a-look/${g.host_id}/${g.group_id}`))),
    onSettled: () => client.invalidateQueries(),
  })
  const list = guesses.data ?? []
  return (
    <Card
      title="Needs a look"
      detail="Sentinel was not sure"
      actions={
        mayEdit &&
        list.length > 1 && (
          <Button size="sm" busy={answer.isPending} onClick={() => answer.mutate({ items: list, accept: true })}>
            Accept all {list.length}
          </Button>
        )
      }
    >
      {answer.error && (
        <div className="mb-3">
          <FormError error={answer.error} />
        </div>
      )}
      {guesses.isPending ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : guesses.isError ? (
        <p className="text-sm text-muted">The guesses could not be loaded: {guesses.error.message}</p>
      ) : list.length === 0 ? (
        <p className="text-sm text-muted">Nothing to look at. Guesses show here when hosts are added.</p>
      ) : (
        <div className="md:max-h-96 overflow-auto">
          <table className="w-full text-sm" aria-label="Needs a look">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-2 pr-3 font-medium">Host</th>
                <th className="py-2 pr-3 font-medium">Guess</th>
                <th className="py-2 pr-3 font-medium">Why unsure</th>
                {mayEdit && (
                  <th className="py-2">
                    <span className="sr-only">Answer</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {list.map((g) => (
                <tr key={`${g.host_id}-${g.group_id}`} className="border-b border-line/60 last:border-0">
                  <td className="break-words py-2 pr-3">
                    <Link to={`/hosts/${g.host_id}`} className="text-brand hover:underline">
                      {g.host}
                    </Link>
                  </td>
                  <td className="py-2 pr-3">
                    {g.group}: {g.choice}
                  </td>
                  <td className="py-2 pr-3 text-muted">{g.reason}</td>
                  {mayEdit && (
                    <td className="whitespace-nowrap py-1.5 text-right">
                      <Button size="sm" aria-label={`Accept ${g.choice} for ${g.host}`} disabled={answer.isPending} onClick={() => answer.mutate({ items: [g], accept: true })}>
                        Accept
                      </Button>
                      <Button size="sm" variant="ghost" className="ml-1" aria-label={`Dismiss ${g.choice} for ${g.host}`} disabled={answer.isPending} onClick={() => answer.mutate({ items: [g], accept: false })}>
                        Dismiss
                      </Button>
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}
