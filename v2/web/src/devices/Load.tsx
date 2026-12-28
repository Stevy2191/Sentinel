/** How full a port is, as a bar and a number. */
export function Load({ percent }: { percent: number | null }) {
  if (percent === null) return <>—</>
  const p = Math.min(100, percent)
  return (
    <span className="flex items-center gap-2 tabular-nums">
      <span aria-hidden className="h-1.5 w-14 shrink-0 overflow-hidden rounded-full bg-raised">
        <span className="block h-full rounded-full bg-brand" style={{ width: `${p}%` }} />
      </span>
      {percent > 0 && percent < 1 ? '<1' : Math.round(percent)}%
    </span>
  )
}
