import type { ReactNode } from 'react'

const KIND = { plain: 'bg-raised', brand: 'bg-brand/15 text-brand', ok: 'bg-ok/15 text-ok', warn: 'bg-warn/15 text-warn', crit: 'bg-crit/15 text-crit' }

export function Chip({ kind, children }: { kind: keyof typeof KIND; children: ReactNode }) {
  return <span className={`inline-block whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-medium ${KIND[kind]}`}>{children}</span>
}
