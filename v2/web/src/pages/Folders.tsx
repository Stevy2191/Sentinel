import { useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { canEverywhere, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { FolderCard } from '../folders/FolderCard'
import { FolderDialog } from '../folders/FolderDialogs'
import { FolderTree } from '../folders/FolderTree'
import { toTree } from '../folders/tree'
import { useFolders } from '../inventory/queries'
import { Button } from '../ui'

/** The tree every host lives in, and what each folder gives its hosts. */
export function Folders() {
  const mayEdit = canEverywhere(useMe(), 'inventory.edit')
  const folders = useFolders()
  const [params] = useSearchParams()
  const [adding, setAdding] = useState<'folder' | 'site' | null>(null)
  const all = folders.data ?? []
  const asked = params.get('folder')
  const selected = asked === null ? toTree(all)[0]?.folder : all.find((f) => String(f.id) === asked)
  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader
        title="Folders and sites"
        actions={
          mayEdit &&
          folders.data && (
            <>
              <Button onClick={() => setAdding('folder')}>+ Folder</Button>
              <Button variant="primary" onClick={() => setAdding('site')}>
                + Site
              </Button>
            </>
          )
        }
      />
      {folders.isError ? (
        <ErrorState error={folders.error} what="the folders" onRetry={() => void folders.refetch()} />
      ) : folders.isPending ? (
        <div className="h-96 animate-pulse rounded-xl bg-surface" />
      ) : (
        <div className="grid flex-1 gap-4 lg:grid-cols-[minmax(16rem,20rem)_1fr]">
          <div className="min-w-0 rounded-xl border border-line bg-surface p-3">
            <FolderTree folders={all} selected={selected?.id ?? 0} />
          </div>
          {selected ? (
            <FolderCard key={selected.id} folder={selected} folders={all} />
          ) : (
            <div className="rounded-xl border border-line bg-surface p-5 text-sm text-muted">That folder is gone, or you cannot see it. Pick another.</div>
          )}
        </div>
      )}
      {adding && <FolderDialog folders={all} parent={selected} site={adding === 'site'} onClose={() => setAdding(null)} />}
    </div>
  )
}
