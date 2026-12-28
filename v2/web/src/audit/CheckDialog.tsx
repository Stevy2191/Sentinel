import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { Button, Modal } from '../ui'
import { PROBLEMS, type AuditCheck } from './audit'

/** Checks that no entry was changed or removed behind Sentinel's back. */
export function CheckDialog({ onClose }: { onClose: () => void }) {
  const check = useQuery({ queryKey: ['audit', 'verify'], queryFn: ({ signal }) => api<AuditCheck>('POST', '/audit/verify', undefined, signal), gcTime: 0, staleTime: Infinity, retry: false })
  const c = check.data
  return (
    <Modal open onClose={onClose} title="Check the log" description="Every entry carries a fingerprint of itself and of the one before it." footer={<Button onClick={onClose}>Close</Button>}>
      <div className="space-y-3 text-sm" aria-live="polite">
        {check.isError ? (
          <p>
            <strong className="text-crit">The check did not finish.</strong> {check.error.message}
          </p>
        ) : !c ? (
          <p className="text-muted">Checking every entry…</p>
        ) : c.intact ? (
          <>
            <p>
              <strong className="text-ok">✓ The log is intact.</strong> All {c.entries.toLocaleString('en-US')} entries are as they were written.
            </p>
            {c.newest_hash && (
              <div>
                <p className="text-muted">Fingerprint of entry {c.entries.toLocaleString('en-US')}. Note it down outside Sentinel now and then: it proves later that nothing up to here was rewritten.</p>
                <code className="mt-2 block break-all rounded-md border border-line bg-bg p-2 text-xs">{c.newest_hash}</code>
              </div>
            )}
          </>
        ) : (
          <p>
            <strong className="text-crit">✕ The log was tampered with.</strong> Entry {c.broken_at} is wrong: {PROBLEMS[c.problem ?? ''] ?? c.problem}. Someone changed the database directly. Keep a copy of it before doing anything else.
          </p>
        )}
      </div>
    </Modal>
  )
}
