import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Checkbox, Modal, Select, TextInput, cx } from '../ui'
import { Area } from './Area'
import { count, rangesIn, useRules, type Rule } from './discovery'

interface Draft {
  id: number | null
  name: string
  enabled: boolean
  ranges: string
  maker: string
  name_like: string
  folder: string
  daily_limit: string
  tell: Rule['tell']
}

const NEW: Draft = { id: null, name: '', enabled: true, ranges: '', maker: '', name_like: '', folder: '', daily_limit: '20', tell: null }
const draft = (r: Rule): Draft => ({ ...r, ranges: r.ranges.join('\n'), folder: r.folder ? String(r.folder.id) : '', daily_limit: String(r.daily_limit) })
const body = (d: Draft) => ({
  name: d.name.trim(),
  enabled: d.enabled,
  ranges: rangesIn(d.ranges),
  maker: d.maker.trim(),
  name_like: d.name_like.trim(),
  folder_id: Number(d.folder) || null,
  daily_limit: Number(d.daily_limit),
  tell: d.tell?.id ?? null,
})
const same = (a: Draft, b: Draft) => JSON.stringify(body(a)) === JSON.stringify(body(b))

const SHOWN = ['name', 'ranges', 'maker', 'name_like', 'folder_id', 'daily_limit', 'tell']

interface Match {
  id: number
  name: string
  address: string
}

/** Rules that add what scans find, without asking. */
export function RulesDialog({ onClose }: { onClose: () => void }) {
  const client = useQueryClient()
  const me = useMe()
  const all = useRules()
  const folders = useFolders()
  const [edited, setD] = useState<Draft | null>(null)
  const first = all.data?.[0]
  const d = edited ?? (first ? draft(first) : all.data ? NEW : null)
  const saved = all.data?.find((r) => r.id === d?.id)
  const again = () => client.invalidateQueries({ queryKey: ['discovery'] })
  const save = useMutation({
    mutationFn: (x: Draft) => api<Rule>(x.id === null ? 'POST' : 'PUT', `/discovery/auto-add${x.id === null ? '' : `/${x.id}`}`, body(x)),
    onSuccess: async (r) => {
      await again()
      setD(draft(r))
    },
  })
  const remove = useMutation({
    mutationFn: (id: number) => api('DELETE', `/discovery/auto-add/${id}`),
    onSuccess: async () => {
      await again()
      setD(null)
    },
  })
  // Only the conditions count here, so a rule without a name can be tried.
  const attempt = useMutation({ mutationFn: (x: Draft) => api<Match[]>('POST', '/discovery/auto-add/matches', body(x)) })
  const open = (next: Draft | null) => {
    save.reset()
    remove.reset()
    attempt.reset()
    setD(next)
  }
  const set = (part: Partial<Draft>) => {
    attempt.reset()
    if (d) setD({ ...d, ...part })
  }
  const error = save.error ?? attempt.error
  const asks = !!d && (rangesIn(d.ranges).length > 0 || d.maker.trim() !== '' || d.name_like.trim() !== '')
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title="Add automatically"
      footer={
        <>
          {saved && (
            <Button className="mr-auto" busy={remove.isPending} onClick={() => remove.mutate(saved.id)}>
              Delete
            </Button>
          )}
          <Button onClick={onClose}>Close</Button>
          <Button variant="primary" busy={save.isPending} disabled={!d || !asks || !d.name.trim() || (saved && same(draft(saved), d))} onClick={() => d && save.mutate(d)}>
            Save
          </Button>
        </>
      }
    >
      <div className="grid gap-5 sm:grid-cols-[12rem_1fr]">
        <ul aria-label="Rules" className="space-y-1">
          {all.data?.map((r) => (
            <li key={r.id}>
              <button type="button" aria-current={r.id === d?.id || undefined} onClick={() => open(draft(r))} className={cx('w-full rounded-md px-3 py-2 text-left text-sm', r.id === d?.id ? 'bg-raised font-medium' : 'text-muted hover:text-fg')}>
                {r.name}
                <span className="block text-xs font-normal text-muted">{r.enabled ? `${r.added} of ${r.daily_limit} in 24 h` : 'Off'}</span>
              </button>
            </li>
          ))}
          <li>
            <button type="button" aria-current={d?.id === null || undefined} onClick={() => open(NEW)} className={cx('w-full rounded-md px-3 py-2 text-left text-sm text-brand', d?.id === null && 'bg-raised')}>
              + New rule
            </button>
          </li>
        </ul>
        {d && (
          <div className="grid content-start gap-4 sm:grid-cols-2">
            <TextInput label="Name" required maxLength={100} value={d.name} onChange={(e) => set({ name: e.target.value })} error={fieldError(error, 'name')} />
            <Select
              label="Rule is"
              value={d.enabled ? 'on' : 'off'}
              onChange={(e) => set({ enabled: e.target.value === 'on' })}
              options={[
                { value: 'on', label: 'On' },
                { value: 'off', label: 'Off' },
              ]}
            />
            <fieldset className="grid gap-4 rounded-lg border border-line p-4 sm:col-span-2 sm:grid-cols-2">
              <legend className="px-1 text-sm font-semibold">Add a device when all of these fit</legend>
              <div className="sm:row-span-2">
                <Area label="In these ranges" rows={5} value={d.ranges} onChange={(ranges) => set({ ranges })} placeholder={'10.20.40.0/24\n10.20.51.10-10.20.51.200'} error={fieldError(error, 'ranges')} />
              </div>
              <TextInput label="Maker has" maxLength={100} value={d.maker} onChange={(e) => set({ maker: e.target.value })} placeholder="Any" error={fieldError(error, 'maker')} />
              <TextInput label="Name looks like" maxLength={100} value={d.name_like} onChange={(e) => set({ name_like: e.target.value })} placeholder="annex-*" error={fieldError(error, 'name_like')} />
              <div className="flex flex-wrap items-center gap-3 text-sm sm:col-span-2">
                <Button size="sm" busy={attempt.isPending} disabled={!asks} onClick={() => attempt.mutate(d)}>
                  Try on the inbox
                </Button>
                {attempt.data && (
                  <span role="status" title={attempt.data.map((m) => `${m.name} (${m.address})`).join('\n')}>
                    {attempt.data.length === 0
                      ? 'Fits nothing in the inbox now.'
                      : `Fits ${count(attempt.data.length, 'device')}: ${attempt.data
                          .slice(0, 3)
                          .map((m) => m.name)
                          .join(', ')}${attempt.data.length > 3 ? ' and more' : ''}.`}
                  </span>
                )}
              </div>
            </fieldset>
            <Select
              label="Folder"
              value={d.folder}
              onChange={(e) => set({ folder: e.target.value })}
              options={[{ value: '', label: 'As proposed in the inbox' }, ...(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))]}
              error={fieldError(error, 'folder_id')}
            />
            <TextInput label="At most, in 24 hours" type="number" min={1} max={500} value={d.daily_limit} onChange={(e) => set({ daily_limit: e.target.value })} error={fieldError(error, 'daily_limit')} help="The others wait in the inbox." />
            <div className="sm:col-span-2">
              <Checkbox label={d.tell && d.tell.id !== me.user.id ? `Email ${d.tell.name} what it added` : 'Email me what it added'} checked={d.tell !== null} onChange={(e) => set({ tell: e.target.checked ? { id: me.user.id, name: me.user.display_name } : null })} />
              {fieldError(error, 'tell') && <p className="mt-1.5 text-sm text-crit">{fieldError(error, 'tell')}</p>}
            </div>
            <div className="sm:col-span-2 empty:hidden">
              <FormError error={error ?? remove.error} shown={SHOWN} />
            </div>
          </div>
        )}
      </div>
    </Modal>
  )
}
