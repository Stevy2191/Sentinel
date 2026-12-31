import { ErrorState } from '../feedback/ErrorState'
import { EmptyState } from '../feedback/EmptyState'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Button, type Column } from '../ui'
import { HOLDS, SHOWN_ON, reminderText, useCustomFields, type CustomField } from './custom-fields'

const holds = (f: CustomField) => ({ key: f.holds, name: HOLDS.find((h) => h.value === f.holds)?.label ?? f.holds })
const shownOn = (f: CustomField) => ({ key: f.shown_on, name: SHOWN_ON.find((s) => s.value === f.shown_on)?.label ?? f.shown_on })
const FACETS: Facet<CustomField>[] = [
  { key: 'holds', label: 'Holds', of: holds },
  { key: 'shown', label: 'Shown on', of: shownOn },
]
const SEARCH = (f: CustomField) => [f.name, ...f.choices]

/** The custom fields, and on how many hosts each is filled in. */
export function FieldsTab({ onEdit }: { onEdit?: (field: CustomField) => void }) {
  const fields = useCustomFields()
  if (fields.isError) return <ErrorState error={fields.error} what="the custom fields" onRetry={() => void fields.refetch()} />
  if (fields.isPending) return <div className="md:h-full animate-pulse rounded-xl bg-surface" />
  const columns: Column<CustomField>[] = [
    { key: 'name', header: 'Field', sortValue: (f) => f.name, render: (f) => <span className="break-words font-semibold">{f.name}</span> },
    {
      key: 'holds',
      header: 'Holds',
      sortValue: (f) => holds(f).name,
      render: (f) => (
        <>
          {holds(f).name} <span className="line-clamp-2 text-muted">{f.choices.join(', ')}</span>
        </>
      ),
    },
    { key: 'shown', header: 'Shown on', sortValue: (f) => shownOn(f).name },
    {
      key: 'filled',
      header: 'Filled in',
      sortValue: (f) => f.filled,
      render: (f) => (
        <span className="whitespace-nowrap tabular-nums">
          {f.filled.toLocaleString('en-US')} of {f.hosts.toLocaleString('en-US')}
        </span>
      ),
    },
    { key: 'reminder', header: 'Reminder', sortValue: (f) => f.warn_days, render: (f) => reminderText(f) ?? <span className="text-muted">—</span> },
    ...(onEdit
      ? [
          {
            key: 'edit',
            header: '',
            align: 'right' as const,
            render: (f: CustomField) => (
              <Button size="sm" aria-label={`Edit ${f.name}`} onClick={() => onEdit(f)}>
                Edit
              </Button>
            ),
          },
        ]
      : []),
  ]
  return (
    <SiftedTable
      label="Custom fields"
      columns={columns}
      rows={fields.data}
      rowKey={(f) => String(f.id)}
      facets={FACETS}
      search={SEARCH}
      placeholder="Field or choice"
      empty={<EmptyState title="No custom fields">A field is something you write down about a host, such as its asset tag.</EmptyState>}
    />
  )
}
