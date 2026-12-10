import { useEffect, useRef, useState } from 'react'
import { Trash2, Loader2 } from 'lucide-react'
import type { StatusPageMonitorView } from '@/types'
import { getStatusBgColor } from '@/utils/formatters'

interface Props {
  monitors: StatusPageMonitorView[]
  // Omitted for read-only viewers: no remove buttons are shown.
  onRemove?: (monitorId: string) => void
  // When provided, the position column becomes an editable (debounced) input.
  onUpdatePosition?: (monitorId: string, position: number) => Promise<void> | void
}

const DEBOUNCE_MS = 500

export default function MonitorList({ monitors, onRemove, onUpdatePosition }: Props) {
  const editable = Boolean(onUpdatePosition)
  const [values, setValues] = useState<Record<string, number>>({})
  const [savingId, setSavingId] = useState<string | null>(null)
  const timers = useRef<Record<string, number>>({})

  // Sync local input values whenever the monitor list changes (e.g. after a
  // save + refetch reorders rows).
  useEffect(() => {
    setValues(Object.fromEntries(monitors.map((m) => [m.id, m.position ?? 0])))
  }, [monitors])

  const handleChange = (monitorId: string, raw: string) => {
    const n = Number(raw)
    setValues((v) => ({ ...v, [monitorId]: n }))
    if (!onUpdatePosition) return
    window.clearTimeout(timers.current[monitorId])
    timers.current[monitorId] = window.setTimeout(async () => {
      if (!Number.isInteger(n) || n < 1) return
      setSavingId(monitorId)
      try {
        await onUpdatePosition(monitorId, n)
      } finally {
        setSavingId(null)
      }
    }, DEBOUNCE_MS)
  }

  if (monitors.length === 0) {
    return (
      <div className="py-8 text-center text-sm text-slate-500">
        No monitors on this page yet.
      </div>
    )
  }

  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-sm">
        <thead className="border-b border-white/10 text-slate-400">
          <tr>
            <th className="px-4 py-3 font-medium">Monitor</th>
            <th className="px-4 py-3 font-medium">Group</th>
            <th className="px-4 py-3 font-medium">Status</th>
            <th className="px-4 py-3 font-medium">Position</th>
            <th className="px-4 py-3 text-right font-medium">Actions</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-white/5">
          {monitors.map((m, i) => (
            <tr key={m.id} className={i % 2 ? 'bg-white/5' : ''}>
              <td className="px-4 py-3 font-medium">{m.name}</td>
              <td className="px-4 py-3 text-slate-500">{m.group_name || '—'}</td>
              <td className="px-4 py-3">
                <span className={`rounded-md px-2 py-1 text-xs font-medium ${getStatusBgColor(m.status)}`}>
                  {m.status}
                </span>
              </td>
              <td className="px-4 py-3">
                {editable ? (
                  <div className="flex items-center gap-2">
                    <input
                      type="number"
                      min={1}
                      value={values[m.id] ?? m.position ?? 0}
                      onChange={(e) => handleChange(m.id, e.target.value)}
                      className="w-16 rounded-md border border-white/10 bg-slate-900/60 px-2 py-1 text-sm text-white"
                    />
                    {savingId === m.id && (
                      <Loader2 className="h-4 w-4 animate-spin text-slate-400" />
                    )}
                  </div>
                ) : (
                  <span className="text-slate-500">{m.position ?? '—'}</span>
                )}
              </td>
              <td className="px-4 py-3">
                <div className="flex justify-end">
                  {onRemove && (
                    <button
                      className="btn-secondary !px-2 !py-1 text-error-600"
                      title="Remove from page"
                      onClick={() => onRemove(m.id)}
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  )}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
