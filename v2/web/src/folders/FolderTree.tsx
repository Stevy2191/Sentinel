import { useState } from 'react'
import { Link } from 'react-router'
import type { Folder } from '../inventory/queries'
import { cx } from '../ui'
import { chain, toTree, type Branch } from './tree'

/** Every folder, to pick one from. Opens the picked one and those above it. */
export function FolderTree({ folders, selected }: { folders: Folder[]; selected: number }) {
  const [toggled, setToggled] = useState<Record<number, boolean>>({})
  const tree = toTree(folders)
  const way = new Set(chain(folders, selected).map((f) => f.id))
  const top = new Set(tree.map((b) => b.folder.id))
  const isOpen = (id: number) => toggled[id] ?? (way.has(id) || top.has(id))
  const toggle = (id: number) => setToggled({ ...toggled, [id]: !isOpen(id) })
  return (
    <nav aria-label="Folders">
      <Branches of={tree} depth={0} selected={selected} isOpen={isOpen} toggle={toggle} />
    </nav>
  )
}

interface BranchesProps {
  of: Branch[]
  depth: number
  selected: number
  isOpen: (id: number) => boolean
  toggle: (id: number) => void
}

function Branches({ of, depth, ...rest }: BranchesProps) {
  const { selected, isOpen, toggle } = rest
  return (
    <ul className={cx('text-sm', depth > 0 && 'ml-4')}>
      {of.map(({ folder, children }) => (
        <li key={folder.id}>
          <div className={cx('my-0.5 flex items-center rounded-md', folder.id === selected ? 'bg-nav-active font-medium' : 'hover:bg-raised')}>
            {children.length > 0 ? (
              <button type="button" aria-expanded={isOpen(folder.id)} aria-label={`Folders in ${folder.name}`} onClick={() => toggle(folder.id)} className="h-8 w-7 shrink-0 rounded-md">
                <span aria-hidden>{isOpen(folder.id) ? '▾' : '▸'}</span>
              </button>
            ) : (
              <span className="w-7 shrink-0" />
            )}
            <Link to={`?folder=${folder.id}`} aria-current={folder.id === selected || undefined} className="flex min-w-0 flex-1 items-center gap-2 rounded-md py-1.5 pr-2">
              <span className={cx('truncate', depth === 0 && 'font-semibold')}>{folder.name}</span>
              {folder.site && <span className={cx('rounded-full px-2 text-xs', folder.id === selected ? 'bg-fg/15' : 'bg-raised')}>site</span>}
              <span className={cx('tabular-nums', folder.id === selected ? 'text-fg/80' : 'text-muted')}>
                {folder.hosts}
                <span className="sr-only">{folder.hosts === 1 ? ' host' : ' hosts'}</span>
              </span>
            </Link>
          </div>
          {children.length > 0 && isOpen(folder.id) && <Branches of={children} depth={depth + 1} {...rest} />}
        </li>
      ))}
    </ul>
  )
}
