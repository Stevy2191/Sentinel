import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { TestCredential } from '../credentials/TestCredential'
import { Confirm } from '../feedback/Confirm'
import { ErrorState } from '../feedback/ErrorState'
import { OwnCredentialDialog } from '../own-credentials/OwnCredentialDialog'
import { useOwnCredentials, type OwnCredential } from '../own-credentials/own'
import { Time } from '../time/Time'
import { Button, Modal } from '../ui'

type Open = { to: 'new' } | { to: 'test' | 'edit' | 'delete'; one: OwnCredential }

/** Your own sign-ins for network devices. Nobody else sees them. */
export function ProfileCredentials() {
  const own = useOwnCredentials()
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  return (
    <section aria-labelledby="credentials" className="rounded-xl border border-line bg-surface p-6">
      <div className="mb-3 flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 id="credentials" className="text-lg font-semibold">
            Your credentials
          </h2>
          <p className="mt-1 text-sm text-muted">Your own sign-ins for switches and firewalls. Only you see them, and Sentinel uses one only when you choose it.</p>
        </div>
        <Button onClick={() => setOpen({ to: 'new' })}>+ Credential</Button>
      </div>
      {own.isError && !own.data && <ErrorState error={own.error} what="your credentials" onRetry={() => void own.refetch()} />}
      {own.data && own.data.length > 0 && (
        <table className="w-full text-sm" aria-label="Your credentials">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-medium">Name</th>
              <th className="px-3 py-2 font-medium max-sm:hidden">User</th>
              <th className="px-3 py-2 font-medium max-md:hidden">Signs in with</th>
              <th className="px-3 py-2 font-medium max-md:hidden">Last used</th>
              <th className="py-2">
                <span className="sr-only">Change</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {own.data.map((c) => (
              <tr key={c.id} className="border-b border-line/60 last:border-0">
                <td className="py-2.5 pr-3 font-medium [overflow-wrap:anywhere]">{c.name}</td>
                <td className="px-3 py-2.5 [overflow-wrap:anywhere] max-sm:hidden">{c.user}</td>
                <td className="px-3 py-2.5 max-md:hidden">{c.sign_in === 'key' ? 'Private key' : 'Password'}</td>
                <td className="px-3 py-2.5 max-md:hidden">
                  <LastUsed of={c} />
                </td>
                <td className="py-2 text-right">
                  <span className="inline-flex flex-wrap justify-end gap-1">
                    {(['test', 'edit', 'delete'] as const).map((to) => (
                      <Button key={to} size="sm" variant={to === 'edit' ? undefined : 'ghost'} aria-label={`${LABELS[to]} ${c.name}`} onClick={() => setOpen({ to, one: c })}>
                        {LABELS[to]}
                      </Button>
                    ))}
                  </span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {open?.to === 'new' && <OwnCredentialDialog onClose={close} />}
      {open?.to === 'edit' && <OwnCredentialDialog credential={open.one} onClose={close} />}
      {open?.to === 'delete' && <Delete one={open.one} onClose={close} />}
      {open?.to === 'test' && (
        <Modal open onClose={close} title={`Test ${open.one.name}`} description="Signs in to a device and out again." footer={<Button onClick={close}>Close</Button>}>
          <TestCredential own saved={open.one.id} />
        </Modal>
      )}
    </section>
  )
}

const LABELS = { test: 'Test', edit: 'Edit', delete: 'Delete' }

function LastUsed({ of }: { of: OwnCredential }) {
  const last = of.last_used
  if (!last) return <span className="text-muted">Never</span>
  return (
    <>
      {last.host && `${last.host.name}, `}
      <Time at={last.at} style="relative" />
      {last.error && (
        <span className="block break-words text-warn">
          <span aria-hidden>▲</span> {last.error}
        </span>
      )}
    </>
  )
}

function Delete({ one, onClose }: { one: OwnCredential; onClose: () => void }) {
  const client = useQueryClient()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/own-credentials/${one.id}`),
    onSuccess: async () => {
      onClose()
      await client.invalidateQueries({ queryKey: ['own-credentials'] })
      void client.invalidateQueries({ queryKey: ['tools', 'places'] })
    },
  })
  return (
    <Confirm title={`Delete ${one.name}?`} action="Delete" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
      Its secrets are gone for good.
    </Confirm>
  )
}
