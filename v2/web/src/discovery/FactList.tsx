/** What a device says of itself, without what it does not say. */
export function FactList({ facts }: { facts: Array<[label: string, value: string | null]> }) {
  const said = facts.filter((f): f is [string, string] => !!f[1])
  if (said.length === 0) return null
  return (
    <dl className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
      {said.map(([label, value]) => (
        <div key={label} className="flex min-w-0 gap-3">
          <dt className="w-28 shrink-0 text-muted">{label}</dt>
          <dd className="min-w-0 break-words">{value}</dd>
        </div>
      ))}
    </dl>
  )
}
