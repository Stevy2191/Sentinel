import { useState } from 'react'
import { fieldError } from '../../api/field-error'
import { Confirm } from '../../feedback/Confirm'
import { FormError } from '../../feedback/FormError'
import { UnsavedGuard } from '../../feedback/UnsavedGuard'
import { Button, Checkbox } from '../../ui'
import type { Figures } from '../figures'
import { AddBox } from './AddBox'
import { MAX_BOXES, needs, type OverviewPage } from './boxes'
import { useBoxes, useDeletePage, useSavePage, type Draft } from './data'
import { EditGrid, type EditBox } from './EditGrid'
import { freePlace, settle } from './grid'

interface EditPageProps {
  /** Null for a new page. */
  id: number | null
  start: Draft
  site: string
  figures: Figures | undefined
  onSaved: (page: OverviewPage) => void
  onDeleted: () => void
  onCancel: () => void
}

/** Puts a page together. Nothing is saved until Save. */
export function EditPage({ id, start, site, figures, onSaved, onDeleted, onCancel }: EditPageProps) {
  const [name, setName] = useState(start.name)
  const [shared, setShared] = useState(start.shared)
  const [boxes, setBoxes] = useState<EditBox[]>(() => start.boxes.map((b, key) => ({ ...b, key })))
  const [changed, setChanged] = useState(false)
  const [adding, setAdding] = useState(false)
  const [added, setAdded] = useState<number | null>(null)
  const [asking, setAsking] = useState(false)
  const save = useSavePage()
  const remove = useDeletePage()
  const data = useBoxes(needs(boxes), site).data
  const put = (next: EditBox[]) => {
    setBoxes(settle(next) as EditBox[])
    setChanged(true)
  }
  const wrong = fieldError(save.error, 'name')
  return (
    <div data-full className="grid gap-4">
      <h1 className="sr-only">{id === null ? 'New page' : `Change ${start.name}`}</h1>
      <form
        className="flex flex-wrap items-center gap-x-5 gap-y-3"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate({ id, name, shared, boxes }, { onSuccess: onSaved })
        }}
      >
        <input
          aria-label="Name of the page"
          aria-invalid={wrong ? true : undefined}
          value={name}
          required
          maxLength={64}
          onChange={(e) => {
            setName(e.target.value)
            setChanged(true)
          }}
          className={`h-11 w-72 rounded-md border bg-bg px-3 text-xl font-semibold ${wrong ? 'border-crit' : 'border-line'}`}
        />
        <Checkbox
          label="Everyone can open it"
          checked={shared}
          onChange={(e) => {
            setShared(e.target.checked)
            setChanged(true)
          }}
        />
        <div className="ml-auto flex flex-wrap items-center gap-2">
          {id !== null && (
            <Button variant="ghost" onClick={() => setAsking(true)}>
              Delete page
            </Button>
          )}
          <Button disabled={boxes.length >= MAX_BOXES} onClick={() => setAdding(true)}>
            Add a box
          </Button>
          <Button variant="ghost" onClick={onCancel}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" busy={save.isPending}>
            Save
          </Button>
        </div>
        {(wrong || save.error) && (
          <div className="basis-full">
            {wrong && <p className="text-sm text-crit">{wrong}</p>}
            <FormError error={save.error} shown={['name']} />
          </div>
        )}
      </form>
      {boxes.length === 0 ? (
        <div className="flex min-h-64 flex-col items-center justify-center gap-3 rounded-lg border border-dashed border-line">
          <p className="text-muted">This page is empty.</p>
          <Button onClick={() => setAdding(true)}>Add a box</Button>
        </div>
      ) : (
        <EditGrid boxes={boxes} onChange={put} added={added} site={site} figures={figures} data={data} />
      )}
      {adding && (
        <AddBox
          site={site}
          figures={figures}
          onClose={() => setAdding(false)}
          onAdd={(box) => {
            const key = Math.max(-1, ...boxes.map((b) => b.key)) + 1
            put([...boxes, { ...box, ...freePlace(boxes, box.w, box.h), key }])
            setAdded(key)
            setAdding(false)
          }}
        />
      )}
      {asking && id !== null && (
        <Confirm title={`Delete ${start.name}?`} action="Delete" busy={remove.isPending} error={remove.error} onClose={() => setAsking(false)} onConfirm={() => remove.mutate(id, { onSuccess: onDeleted })}>
          {start.shared ? 'It is gone for everyone who uses it.' : 'It cannot be brought back.'}
        </Confirm>
      )}
      <UnsavedGuard dirty={changed && !save.isSuccess && !remove.isSuccess} />
    </div>
  )
}
