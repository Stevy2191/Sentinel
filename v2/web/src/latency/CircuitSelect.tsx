import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { Select } from '../ui'

interface Choice {
  id: number
  name: string
  site: string
}

/** One of the circuits people wrote down on the pages of sites. */
export function CircuitSelect({ label, help, value, onChange, error }: { label: string; help?: string; value: string; onChange: (id: string) => void; error?: string }) {
  const all = useQuery({ queryKey: ['circuits'], queryFn: ({ signal }) => api<Choice[]>('GET', '/circuits', undefined, signal) })
  const options = [{ value: '', label: 'None' }, ...(all.data ?? []).map((c) => ({ value: String(c.id), label: `${c.name}, ${c.site}` }))]
  // Its circuit was deleted, or is not for everyone's eyes.
  if (value && all.data && !options.some((o) => o.value === value)) options.push({ value, label: 'A circuit you cannot see' })
  return <Select label={label} help={help} value={value} onChange={(e) => onChange(e.target.value)} options={options} error={error} />
}
