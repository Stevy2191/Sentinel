import { ErrorState } from '../feedback/ErrorState'
import { EmptyState } from '../feedback/EmptyState'
import { Button, STICKY_HEAD } from '../ui'
import { HOLDS, SHOWN_ON, reminderText, useCustomFields, type CustomField } from './custom-fields'

/** The custom fields, and on how many hosts each is filled in. */
export function FieldsTab({ onEdit }: { onEdit?: (field: CustomField) => void }) {
  const fields = useCustomFields()
  if (fields.isError) return <ErrorState error={fields.error} what="the custom fields" onRetry={() => void fields.refetch()} />
  if (fields.isPending) return <div className="md:h-full animate-pulse rounded-xl bg-surface" />
  return (
    <div className="flex md:h-full flex-col rounded-xl border border-line bg-surface">
      <div className="min-h-0 flex-1 overflow-auto">
        {fields.data.length === 0 ? (
          <EmptyState title="No custom fields">A field is something you write down about a host, such as its asset tag.</EmptyState>
        ) : (
          <table className="w-full text-sm" aria-label="Custom fields">
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="py-2 pl-5 pr-3 font-medium">Field</th>
                <th className="px-3 py-2 font-medium">Holds</th>
                <th className="px-3 py-2 font-medium">Shown on</th>
                <th className="px-3 py-2 font-medium">Filled in</th>
                <th className="px-3 py-2 font-medium">Reminder</th>
                {onEdit && (
                  <th className="py-2 pr-5">
                    <span className="sr-only">Change</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {fields.data.map((f) => (
                <tr key={f.id} className="border-b border-line/60">
                  <td className="break-words py-2.5 pl-5 pr-3 font-semibold">{f.name}</td>
                  <td className="break-words px-3 py-2.5">
                    {HOLDS.find((h) => h.value === f.holds)?.label} <span className="line-clamp-2 text-muted">{f.choices.join(', ')}</span>
                  </td>
                  <td className="px-3 py-2.5">{SHOWN_ON.find((s) => s.value === f.shown_on)?.label}</td>
                  <td className="whitespace-nowrap px-3 py-2.5 tabular-nums">
                    {f.filled.toLocaleString('en-US')} of {f.hosts.toLocaleString('en-US')}
                  </td>
                  <td className="px-3 py-2.5">{reminderText(f) ?? <span className="text-muted">—</span>}</td>
                  {onEdit && (
                    <td className="py-2 pr-5 text-right">
                      <Button size="sm" aria-label={`Edit ${f.name}`} onClick={() => onEdit(f)}>
                        Edit
                      </Button>
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
      <p className="border-t border-line px-5 py-3 text-sm text-muted">{fields.data.length === 1 ? '1 field' : `${fields.data.length} fields`}</p>
    </div>
  )
}
