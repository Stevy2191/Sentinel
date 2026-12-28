import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { cx } from './cx'
import { ToastContext, type ToastInput } from './toast-context'

interface Toast extends ToastInput {
  id: number
}

const MAX = 4
const TTL_MS = 5000

const STYLE = {
  success: 'border-ok/40',
  error: 'border-crit/50',
  info: 'border-brand/40',
} as const

const DOT = { success: 'bg-ok', error: 'bg-crit', info: 'bg-brand' } as const

/** Holds the toast stack. Errors are announced assertively and don't expire. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([])
  const next = useRef(1)
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>())

  const dismiss = useCallback((id: number) => {
    setToasts((ts) => ts.filter((t) => t.id !== id))
    const t = timers.current.get(id)
    if (t) clearTimeout(t)
    timers.current.delete(id)
  }, [])

  const push = useCallback(
    (input: ToastInput) => {
      const id = next.current++
      setToasts((ts) => [...ts, { ...input, id }].slice(-MAX))
      if (input.kind !== 'error') timers.current.set(id, setTimeout(() => dismiss(id), TTL_MS))
    },
    [dismiss],
  )

  useEffect(() => {
    const all = timers.current
    return () => all.forEach(clearTimeout)
  }, [])

  const api = useMemo(() => ({ push }), [push])

  return (
    <ToastContext.Provider value={api}>
      {children}
      <div className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2">
        {toasts.map((t) => (
          <div
            key={t.id}
            role={t.kind === 'error' ? 'alert' : 'status'}
            className={cx('pointer-events-auto flex gap-3 rounded-lg border bg-surface p-3 shadow-xl', STYLE[t.kind])}
          >
            <span className={cx('mt-1.5 h-2 w-2 shrink-0 rounded-full', DOT[t.kind])} aria-hidden />
            <div className="min-w-0 flex-1">
              <p className="text-sm font-medium text-fg">{t.title}</p>
              {t.detail && <p className="mt-0.5 text-xs text-muted">{t.detail}</p>}
            </div>
            <button
              type="button"
              onClick={() => dismiss(t.id)}
              className="h-6 w-6 shrink-0 rounded text-muted hover:bg-raised hover:text-fg"
              aria-label="Dismiss"
            >
              ×
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  )
}
