import type { ReactNode } from 'react'

const KIND = { plain: 'bg-raised', brand: 'bg-raised text-muted', ok: 'quiet text-ok', warn: 'bg-warn/15 text-warn', crit: 'bg-crit/15 text-crit' }

export function Chip({ kind, children }: { kind: keyof typeof KIND; children: ReactNode }) {
  return <span className={`inline-block whitespace-nowrap rounded px-2 py-0.5 text-xs font-medium ${KIND[kind]}`}>{children}</span>
}
