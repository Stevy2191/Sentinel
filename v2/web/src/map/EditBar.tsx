import { useEffect, useState } from 'react'
import { Time } from '../time/Time'
import { Button, Modal } from '../ui'
import { nameOf, type MapDevice } from './map'
import type { Editing } from './use-editing'

export type Tool = 'link' | 'note' | 'zone' | null

const TOOLS: Array<{ tool: Exclude<Tool, null>; name: string }> = [
  { tool: 'link', name: 'Draw link' },
  { tool: 'note', name: 'Add note' },
  { tool: 'zone', name: 'Add zone' },
]

interface EditBarProps {
  editing: Editing
  tool: Tool
  /** The first end of a link that is being drawn. */
  first: MapDevice | undefined
  onTool: (tool: Tool) => void
  onZoom: (by: number) => void
  onFit: () => void
}

/** Above the map while it is changed by hand. */
export function EditBar({ editing, tool, first, onTool, onZoom, onFit }: EditBarProps) {
  const [leaving, setLeaving] = useState(false)
  const { dirty, busy, canUndo, overtaken, saved } = editing
  useEffect(() => {
    if (!tool) return
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onTool(null)
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [tool, onTool])
  const stop = () => {
    setLeaving(false)
    onTool(null)
    editing.stop()
  }
  const hint = tool === 'link' ? (first ? `From ${nameOf(first)}: click the other device` : 'Click the first device') : tool === 'note' ? 'Click where the note goes' : tool === 'zone' ? 'Drag over the devices' : ''
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 rounded-t-xl border-b border-line bg-brand/15 px-4 py-2.5 text-sm">
        <span className="mr-2 font-semibold">Editing layout</span>
        {TOOLS.map((t) => (
          <Button key={t.tool} variant={tool === t.tool ? 'primary' : 'secondary'} aria-pressed={tool === t.tool} onClick={() => onTool(tool === t.tool ? null : t.tool)}>
            {t.name}
          </Button>
        ))}
        <Button disabled={!canUndo || busy !== null} onClick={() => void editing.undo()}>
          Undo
        </Button>
        <span role="status" className="ml-2 text-fg">
          {hint}
        </span>
        <div className="ml-auto flex flex-wrap gap-2">
          <Button aria-label="Zoom out" onClick={() => onZoom(1 / 1.3)}>
            −
          </Button>
          <Button aria-label="Zoom in" onClick={() => onZoom(1.3)}>
            +
          </Button>
          <Button onClick={onFit}>Fit</Button>
          <Button onClick={() => (dirty ? setLeaving(true) : stop())}>Cancel</Button>
          <Button variant="primary" busy={busy === 'save'} disabled={!dirty || busy !== null || overtaken} onClick={() => void editing.save().then((ok) => ok && onTool(null))}>
            Save layout
          </Button>
        </div>
      </div>
      {overtaken && (
        <div role="alert" className="flex flex-wrap items-center gap-3 border-b border-line bg-warn/15 px-4 py-2.5 text-sm">
          <span className="font-medium">
            {saved.changed?.by ?? 'Someone'} changed this map {saved.changed && <Time at={saved.changed.at} style="relative" />}.
          </span>
          <Button size="sm" disabled={busy !== null} onClick={() => void editing.join()}>
            {dirty ? 'Add my changes to theirs' : 'Show it'}
          </Button>
          {dirty && (
            <Button size="sm" onClick={stop}>
              Discard mine
            </Button>
          )}
        </div>
      )}
      <Modal
        open={leaving}
        onClose={() => setLeaving(false)}
        title="Discard your changes?"
        size="sm"
        footer={
          <>
            <Button variant="danger" onClick={stop}>
              Discard
            </Button>
            <Button variant="primary" onClick={() => setLeaving(false)}>
              Keep editing
            </Button>
          </>
        }
      >
        <p className="text-sm text-muted">Your changes to this map have not been saved.</p>
      </Modal>
    </>
  )
}
