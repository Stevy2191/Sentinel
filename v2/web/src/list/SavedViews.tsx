import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Popover, TextInput, cx } from '../ui'

interface View {
  id: number
  name: string
  query: string
}

interface SavedViewsProps {
  page: 'hosts' | 'problems' | 'services'
  /** What the list shows now, as a query string. */
  current: string
  onPick: (query: string) => void
}

const useViews = (page: SavedViewsProps['page']) => useQuery({ queryKey: ['views', page], queryFn: ({ signal }) => api<View[]>('GET', `/views?page=${page}`, undefined, signal) })

/** Filters and sorting under a name; each person has their own. */
export function SavedViews({ page, current, onPick }: SavedViewsProps) {
  const views = useViews(page)
  const active = current === '' ? 'Default' : (views.data?.find((v) => v.query === current)?.name ?? 'Unsaved')
  return (
    <Popover
      label={
        <span className="max-w-48 truncate">
          <span className="text-muted">View:</span> {active}
        </span>
      }
      title="Saved views"
    >
      {(close) => <ViewList page={page} current={current} onPick={onPick} close={close} />}
    </Popover>
  )
}

/** The same list, for a panel that holds more. */
export function ViewList({ page, current, onPick, close }: SavedViewsProps & { close: () => void }) {
  const client = useQueryClient()
  const key = ['views', page]
  const views = useViews(page)
  const [name, setName] = useState('')
  const changed = () => client.invalidateQueries({ queryKey: key })
  const save = useMutation({
    mutationFn: () => api('PUT', '/views', { page, name, query: current }),
    onSuccess: () => {
      setName('')
      return changed()
    },
  })
  const remove = useMutation({ mutationFn: (id: number) => api('DELETE', `/views/${id}`), onSettled: changed })

  const item = (label: string, query: string) => (
    <button
      type="button"
      aria-current={query === current || undefined}
      onClick={() => {
        onPick(query)
        close()
      }}
      className={cx('min-w-0 flex-1 truncate rounded px-2 py-1.5 text-left text-sm hover:bg-raised', query === current && 'font-semibold text-brand')}
    >
      {label}
    </button>
  )

  return (
    <div className="space-y-3">
      <ul>
        <li className="flex">{item('Default', '')}</li>
        {views.data?.map((v) => (
          <li key={v.id} className="flex items-center gap-1">
            {item(v.name, v.query)}
            <Button size="sm" variant="ghost" aria-label={`Delete the view ${v.name}`} busy={remove.isPending && remove.variables === v.id} onClick={() => remove.mutate(v.id)}>
              <span aria-hidden>✕</span>
            </Button>
          </li>
        ))}
      </ul>
      <FormError error={views.error ?? remove.error} />
      {current === '' ? (
        <p className="border-t border-line pt-3 text-xs text-muted">Filter or sort the list, then save it here under a name.</p>
      ) : (
        <form
          className="space-y-2 border-t border-line pt-3"
          onSubmit={(e) => {
            e.preventDefault()
            save.mutate()
          }}
        >
          <TextInput label="Save what you see as" value={name} onChange={(e) => setName(e.target.value)} required maxLength={64} error={fieldError(save.error, 'name')} help="The same name replaces the old view." />
          <FormError error={save.error} shown={['name']} />
          <Button type="submit" size="sm" variant="primary" busy={save.isPending}>
            Save view
          </Button>
        </form>
      )}
    </div>
  )
}
