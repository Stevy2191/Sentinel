import { useEffect, useRef } from 'react'
import { cx } from '../ui'
import { useMibPlace, type MibEntry } from './mibs'

interface TreeNodeProps {
  entry: MibEntry
  depth: number
  open: ReadonlySet<string>
  chosen: string
  onToggle: (oid: string) => void
  onChoose: (oid: string) => void
}

/** A place in the tree, and what is below it once it is open. */
export function TreeNode({ entry, depth, open, chosen, onToggle, onChoose }: TreeNodeProps) {
  const isOpen = open.has(entry.oid)
  const below = useMibPlace(entry.oid, isOpen && entry.children > 0)
  const name = useRef<HTMLButtonElement>(null)
  const isChosen = entry.oid === chosen
  useEffect(() => {
    if (isChosen) name.current?.scrollIntoView({ block: 'nearest' })
  }, [isChosen])
  return (
    <li role="treeitem" aria-expanded={entry.children > 0 ? isOpen : undefined} aria-selected={isChosen} aria-label={entry.name || entry.oid}>
      <div className={cx('flex items-center rounded', isChosen ? 'bg-nav-active' : 'hover:bg-raised')} style={{ paddingLeft: `${depth * 0.75}rem` }}>
        {entry.children > 0 ? (
          <button type="button" aria-label={`${isOpen ? 'Close' : 'Open'} ${entry.name || entry.oid}`} onClick={() => onToggle(entry.oid)} className="h-6 w-6 shrink-0 text-muted hover:text-fg">
            {isOpen ? '▾' : '▸'}
          </button>
        ) : (
          <span className="w-6 shrink-0" />
        )}
        <button type="button" ref={name} onClick={() => onChoose(entry.oid)} className={cx('min-w-0 flex-1 truncate py-0.5 text-left', !entry.readable && !isChosen && 'text-muted')} title={entry.name}>
          {entry.name || entry.oid}
        </button>
      </div>
      {isOpen && below.data && (
        <ul role="group">
          {below.data.below.map((e) => (
            <TreeNode key={e.oid} entry={e} depth={depth + 1} open={open} chosen={chosen} onToggle={onToggle} onChoose={onChoose} />
          ))}
        </ul>
      )}
    </li>
  )
}
