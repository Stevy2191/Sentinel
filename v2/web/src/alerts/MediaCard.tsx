import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { ErrorState } from '../feedback/ErrorState'
import { Button, cx, useToast } from '../ui'
import { andUp, blocked, mediaPath, useChannels, useMedia, type Media } from './media'
import { MediaDialog } from './MediaDialog'

/** How a person is reached: your own media, or those of `user`. */
export function MediaCard({ title, user, className }: { title: string; user?: number; className?: string }) {
  const media = useMedia(user)
  const channels = useChannels()
  const toast = useToast()
  const [open, setOpen] = useState<Media | 'new' | null>(null)
  const guard = useStepUp()
  const test = useMutation({
    mutationFn: (m: Media) => guard(() => api('POST', `${mediaPath(user)}/${m.id}/test`)),
    onSuccess: (_, m) => toast.push({ kind: 'success', title: 'Test message on its way', detail: `To ${m.send_to}` }),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not send a test', detail: e.message }),
  })
  const problems = [...new Set(media.data?.flatMap((m) => (m.enabled ? (blocked(m, channels.data) ?? []) : [])))]
  return (
    <section aria-label={title} className={cx('rounded-xl border border-line bg-surface p-6', className)}>
      <div className="mb-3 flex items-center gap-3">
        <h2 className="min-w-0 flex-1 break-words text-lg font-semibold">{title}</h2>
        <Button onClick={() => setOpen('new')}>+ Add media</Button>
      </div>
      {media.isError && !media.data && <ErrorState error={media.error} what="the media" onRetry={() => void media.refetch()} />}
      {media.data?.length === 0 && <p className="text-sm text-muted">None, so no alerts.</p>}
      {media.data && media.data.length > 0 && (
        <table className="w-full text-sm" aria-label="Media">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-medium">Media</th>
              <th className="px-3 py-2 font-medium">Send to</th>
              <th className="px-3 py-2 font-medium max-sm:hidden">Severities</th>
              <th className="px-3 py-2 font-medium max-sm:hidden">When</th>
              <th className="py-2">
                <span className="sr-only">Change</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {media.data.map((m) => {
              return (
                <tr key={m.id} className={cx('border-b border-line/60 last:border-0', !m.enabled && 'text-muted')}>
                  <td className="py-2.5 pr-3">
                    {m.channel}
                    {!m.enabled && ' (off)'}
                  </td>
                  <td className="px-3 py-2.5 [overflow-wrap:anywhere]">
                    {m.send_to ?? <span className="text-muted">No address</span>}
                  </td>
                  <td className="px-3 py-2.5 max-sm:hidden">{andUp(m.min_severity)}</td>
                  <td className="break-words px-3 py-2.5 max-sm:hidden">{m.time_period}</td>
                  <td className="whitespace-nowrap py-2 text-right">
                    <Button size="sm" variant="ghost" aria-label={`Test ${m.channel} to ${m.send_to ?? 'nobody'}`} disabled={!m.send_to} busy={test.isPending && test.variables.id === m.id} onClick={() => test.mutate(m)}>
                      Test
                    </Button>
                    <Button size="sm" className="ml-1" aria-label={`Edit ${m.channel} to ${m.send_to ?? 'nobody'}`} onClick={() => setOpen(m)}>
                      Edit
                    </Button>
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      )}
      {problems.map((p) => (
        <p key={p} className="mt-3 text-sm text-warn">
          <span aria-hidden>▲</span> {p}
        </p>
      ))}
      {open && channels.data && <MediaDialog media={open === 'new' ? undefined : open} channels={channels.data} user={user} onClose={() => setOpen(null)} />}
    </section>
  )
}
