import { useDeferredValue, useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { offerKey } from '../devices/devices'
import type { HostStatus, PageOf } from '../status/types'
import { StateBadge } from '../status/StateBadge'
import { Button, Modal, STICKY_HEAD, TextInput, cx } from '../ui'
import type { ProfileTry } from './profiles'

interface TryDialogProps {
  /** With `source` when it is not saved yet. */
  profile: { id: string; name: string; source?: string }
  /** The host in the search at first. */
  start?: { name: string }
  onClose: () => void
}

/** Reads a host as a profile says, and shows what comes back. */
export function TryDialog({ profile, start, onClose }: TryDialogProps) {
  const [text, setText] = useState(start?.name ?? '')
  const [host, setHost] = useState<{ id: number; name: string }>()
  const q = useDeferredValue(text.trim())
  const hosts = useQuery({
    queryKey: ['device-profiles', 'hosts', q],
    queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?${q ? `q=${encodeURIComponent(q)}&` : ''}sort=name&limit=50`, undefined, signal),
    placeholderData: (last) => last,
  })
  const run = useMutation({ mutationFn: (id: number) => api<ProfileTry>('POST', '/device-profiles/test', { host_id: id, ...(profile.source === undefined ? { id: profile.id } : { source: profile.source }) }) })
  const pick = (h: { id: number; name: string }) => {
    setHost(h)
    run.mutate(h.id)
  }
  return (
    <Modal open onClose={onClose} size="xl" title={`Try ${profile.name} on a host`} footer={<Button onClick={onClose}>Close</Button>}>
      <div className="grid gap-5 md:grid-cols-[minmax(12rem,1fr)_minmax(0,2fr)]">
        <div className="min-w-0 space-y-2">
          <TextInput label="Host" type="search" value={text} onChange={(e) => setText(e.target.value)} />
          <ul aria-label="Hosts" className="h-72 overflow-y-auto rounded-lg border border-line p-1 text-sm">
            {hosts.data?.items.map((h) => (
              <li key={h.id}>
                <button type="button" disabled={run.isPending} aria-pressed={h.id === host?.id} onClick={() => pick(h)} className={cx('w-full break-words rounded px-2.5 py-1.5 text-left hover:bg-raised', h.id === host?.id && 'bg-raised font-semibold')}>
                  {h.name}
                </button>
              </li>
            ))}
          </ul>
        </div>
        <div className="min-w-0 text-sm" aria-live="polite">
          {!host ? (
            <p className="text-muted">Pick a host. Nothing is saved.</p>
          ) : run.isPending ? (
            <p className="text-muted">Reading {host.name}…</p>
          ) : run.isError ? (
            <p className="text-crit">{run.error.message}</p>
          ) : (
            run.data && (
              <>
                <p className={cx('mb-2', !run.data.ok && 'text-crit')}>{run.data.message}</p>
                {run.data.values.length > 0 && (
                  <div className="max-h-80 overflow-y-auto">
                    <table className="w-full" aria-label="What it gave">
                      <thead className={STICKY_HEAD}>
                        <tr>
                          <th className="py-2 pr-4 font-medium">Name</th>
                          <th className="py-2 pr-4 font-medium">Now</th>
                          <th className="py-2 font-medium">State</th>
                        </tr>
                      </thead>
                      <tbody>
                        {run.data.values.map((v) => (
                          <tr key={offerKey(v.params)} className="border-b border-line/60 last:border-0">
                            <td className="break-words py-2 pr-4">{v.name}</td>
                            <td className="break-words py-2 pr-4 text-muted">{v.now}</td>
                            <td className="py-2">
                              <StateBadge of="service" state={v.state} />
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )
          )}
        </div>
      </div>
    </Modal>
  )
}
