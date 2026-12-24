import { ApiError, HeldError } from '../api/client'

/** Why a form was refused, unless every reason already shows at a field. */
export function FormError({ error, shown = [] }: { error: unknown; shown?: string[] }) {
  if (!error) return null
  if (error instanceof HeldError) {
    return (
      <p role="status" className="rounded-md border border-line bg-raised px-3 py-2 text-sm">
        {error.message} Nothing has changed yet.
      </p>
    )
  }
  let text = error instanceof Error ? error.message : 'Something went wrong.'
  if (error instanceof ApiError) {
    const fields = Object.entries(error.fields)
    const rest = fields.filter(([f]) => !shown.includes(f)).map(([, why]) => why)
    if (fields.length > 0 && rest.length === 0) return null
    if (rest.length > 0) text = rest.join(' ')
  }
  return (
    <p role="alert" className="rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">
      {text}
    </p>
  )
}
