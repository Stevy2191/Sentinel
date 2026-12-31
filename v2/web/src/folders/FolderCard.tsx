import { useState } from 'react'
import { useMutation, useQueries, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { canEverywhere, useMe } from '../auth/session'
import { useCredentialNames } from '../credentials/credentials'
import { FormError } from '../feedback/FormError'
import type { EffectiveSetting } from '../host/settings-source'
import { SettingDialog } from '../inventory/SettingDialog'
import { SETTINGS, isListed, settingName, settingText } from '../inventory/settings'
import { folderPath, useTagGroups, type Folder } from '../inventory/queries'
import { Button, Modal, Select, buttonClass } from '../ui'
import { DeleteFolderDialog } from './DeleteFolderDialog'
import { FolderDialog, MoveFolderDialog } from './FolderDialogs'
import { chain, inheritedTags, type FolderTag, type TagHere } from './tree'

type Open = 'edit' | 'move' | 'delete'

/** One folder: what it is, and the settings and tags its hosts take from it. */
export function FolderCard({ folder, folders }: { folder: Folder; folders: Folder[] }) {
  const mayEdit = canEverywhere(useMe(), 'inventory.edit')
  const [open, setOpen] = useState<Open | null>(null)
  const close = () => setOpen(null)
  const root = folder.parent_id === null
  return (
    <section aria-labelledby="folder-name" className="min-w-0 rounded-lg light-edge bg-surface p-5">
      <div className="flex flex-wrap items-center gap-2">
        <h2 id="folder-name" className="mr-auto min-w-0 break-words text-lg font-semibold">
          {folderPath(folder)}
        </h2>
        <Link to={`/hosts?folder_id=${folder.id}`} className={buttonClass('secondary', 'sm')}>
          {folder.hosts === 1 ? 'See its host' : `See its ${folder.hosts} hosts`}
        </Link>
        {mayEdit && (
          <>
            <Button size="sm" onClick={() => setOpen('edit')}>
              Edit
            </Button>
            {!root && (
              <>
                <Button size="sm" onClick={() => setOpen('move')}>
                  Move
                </Button>
                <Button size="sm" onClick={() => setOpen('delete')}>
                  Delete
                </Button>
              </>
            )}
          </>
        )}
      </div>
      {folder.site && <SiteDetails folder={folder} />}
      {folder.notes_html && <div className="help-text mt-3 text-sm" dangerouslySetInnerHTML={{ __html: folder.notes_html }} />}
      <p className="mt-3 text-sm text-muted">Settings here apply to every host inside, unless a subfolder, a rule or the host overrides them.</p>
      <FolderSettings folder={folder} folders={folders} mayEdit={mayEdit} />
      {open === 'edit' && <FolderDialog folders={folders} folder={folder} site={!!folder.site} onClose={close} />}
      {open === 'move' && <MoveFolderDialog folders={folders} folder={folder} onClose={close} />}
      {open === 'delete' && <DeleteFolderDialog folder={folder} onClose={close} />}
    </section>
  )
}

function SiteDetails({ folder: { site } }: { folder: Folder }) {
  if (!site) return null
  const rows = [
    ['Address', site.address],
    ['Networks', site.networks.join(', ')],
    ['Map position', site.latitude === null ? '' : `${site.latitude}, ${site.longitude}`],
  ].filter(([, v]) => v)
  if (rows.length === 0) return null
  return (
    <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-sm">
      {rows.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-muted">{k}</dt>
          <dd className="break-words">{v}</dd>
        </div>
      ))}
    </dl>
  )
}

function FolderSettings({ folder, folders, mayEdit }: { folder: Folder; folders: Folder[]; mayEdit: boolean }) {
  const names = useCredentialNames()
  const [editing, setEditing] = useState<string | null>(null)
  const settings = useQuery({ queryKey: ['folder', folder.id, 'settings'], queryFn: ({ signal }) => api<EffectiveSetting[]>('GET', `/folders/${folder.id}/settings`, undefined, signal) })
  const above = chain(folders, folder.id)
  const tags = useQueries({
    queries: above.map((f) => ({ queryKey: ['folder', f.id, 'tags'], queryFn: ({ signal }: { signal: AbortSignal }) => api<FolderTag[]>('GET', `/folders/${f.id}/tags`, undefined, signal) })),
  })
  const error = settings.error ?? tags.find((t) => t.error)?.error
  if (error) return <p className="mt-3 text-sm text-muted">The settings could not be loaded: {error.message}</p>
  if (!settings.data || tags.some((t) => !t.data)) return <div className="mt-3 h-48 animate-pulse rounded bg-raised" />
  const tagged = inheritedTags(above.map((f, i) => ({ folder: f, tags: tags[i]?.data ?? [] })))
  const def = SETTINGS.find((s) => s.key === editing)
  const current = settings.data.find((s) => s.key === editing)
  const change = (key: string, name: string) =>
    mayEdit && (
      <Button size="sm" aria-label={`Change ${name}`} onClick={() => setEditing(key)}>
        Change
      </Button>
    )
  return (
    <div className="mt-3 overflow-x-auto">
      <table className="w-full text-sm" aria-label="Settings">
        <thead className="text-left text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pr-3 font-medium">Setting</th>
            <th className="py-2 pr-3 font-medium">Value</th>
            <th className="py-2 pr-3 font-medium">Comes from</th>
            <th className="w-20 py-2">
              <span className="sr-only">Change</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {settings.data.filter(isListed).map((s) => (
            <tr key={s.key} className="border-b border-line/60">
              <td className="py-2 pr-3">{settingName(s.key)}</td>
              <td className={s.set_here ? 'break-all py-2 pr-3 font-medium' : 'break-all py-2 pr-3'}>{settingText(s.key, s.value, names)}</td>
              <td className="py-2 pr-3">{s.set_here ? <SetHere /> : <span className="text-muted">{s.source.kind === 'folder' ? `inherited from ${s.source.folder_name}` : 'global default'}</span>}</td>
              <td className="py-1.5 text-right">{change(s.key, settingName(s.key))}</td>
            </tr>
          ))}
          <tr>
            <td className="py-3 pr-3 align-top">Tags</td>
            <td className="py-3 pr-3" colSpan={2}>
              {tagged.length === 0 ? (
                <span className="text-muted">None</span>
              ) : (
                <ul className="space-y-1.5">
                  {tagged.map((t) => (
                    <li key={t.group_id} className="flex flex-wrap items-center gap-x-2">
                      <span className={t.from.id === folder.id ? 'font-medium' : ''}>
                        {t.group}: {t.choice}
                      </span>
                      {t.from.id === folder.id ? <SetHere /> : <span className="text-muted">inherited from {t.from.name}</span>}
                    </li>
                  ))}
                </ul>
              )}
            </td>
            <td className="py-2 text-right align-top">{change('tags', 'tags')}</td>
          </tr>
        </tbody>
      </table>
      {def && current && (
        <SettingDialog of={{ folder: folder.id }} description={`For every host in ${folder.name}, unless something nearer sets it.`} def={def} value={current.value} here={current.set_here} onClose={() => setEditing(null)} />
      )}
      {editing === 'tags' && <FolderTagsDialog folder={folder} tags={tagged} onClose={() => setEditing(null)} />}
    </div>
  )
}

const SetHere = () => <span className="rounded bg-brand/15 px-2.5 py-0.5 text-xs font-medium text-brand">set here</span>

function FolderTagsDialog({ folder, tags, onClose }: { folder: Folder; tags: TagHere[]; onClose: () => void }) {
  const client = useQueryClient()
  const groups = useTagGroups()
  const own = (group: number) => String(tags.find((t) => t.group_id === group && t.from.id === folder.id)?.choice_id ?? '')
  const [picked, setPicked] = useState<Record<number, string>>({})
  const save = useMutation({
    mutationFn: async () => {
      for (const [group, choice] of Object.entries(picked)) {
        if (choice === own(Number(group))) continue
        const path = `/folders/${folder.id}/tags/${group}`
        await (choice === '' ? api('DELETE', path) : api('PUT', path, { choice_id: Number(choice) }))
      }
    },
    onSuccess: onClose,
    // Some may be saved even when one was refused.
    onSettled: () => client.invalidateQueries(),
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Tags for ${folder.name}`}
      description="Hosts inside get these, unless a subfolder or the host has its own."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="folder-tags" busy={save.isPending} disabled={!groups.data}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="folder-tags"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          {groups.data?.map((g) => (
            <Select
              key={g.id}
              label={g.name}
              value={picked[g.id] ?? own(g.id)}
              onChange={(e) => setPicked({ ...picked, [g.id]: e.target.value })}
              options={[{ value: '', label: 'Not set here' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]}
            />
          ))}
        </div>
        <FormError error={groups.error ?? save.error} />
      </form>
    </Modal>
  )
}
