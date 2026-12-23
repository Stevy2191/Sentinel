import { Time } from '../time/Time'
import { Button, Modal } from '../ui'
import { actionText, changes, notes, objectText, OUTCOMES, valueText, type AuditEntry } from './audit'

/** Everything about one entry, with each field that changed. */
export function EntryDialog({ entry, onClose }: { entry: AuditEntry; onClose: () => void }) {
  const failed = OUTCOMES[entry.outcome]
  const changed = changes(entry)
  const facts: Array<[string, React.ReactNode]> = [
    ['When', <Time key="at" at={entry.at} style="full" />],
    ['Who', entry.actor_kind === 'api_token' ? `${entry.actor} (API token)` : entry.actor],
    ['Object', objectText(entry)],
    ['From', entry.source_ip ?? '—'],
    ['Result', failed ?? 'Done'],
    ...notes(entry).map((n): [string, React.ReactNode] => [n.name.charAt(0).toUpperCase() + n.name.slice(1), n.value]),
    ['Entry', `${entry.seq} (${entry.action})`],
  ]
  return (
    <Modal open onClose={onClose} title={actionText(entry)} size="lg" footer={<Button onClick={onClose}>Close</Button>}>
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted">{name}</dt>
            <dd className="min-w-0 break-words">{value}</dd>
          </div>
        ))}
      </dl>
      {changed.length > 0 && (
        <div className="mt-4 max-h-96 overflow-auto rounded-lg border border-line">
          <table className="w-full text-sm" aria-label="What changed">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="px-3 py-2 font-medium">Field</th>
                <th className="px-3 py-2 font-medium">Before</th>
                <th className="px-3 py-2 font-medium">After</th>
              </tr>
            </thead>
            <tbody>
              {changed.map((d) => (
                <tr key={d.path} className="border-b border-line/60 align-top last:border-0">
                  <td className="px-3 py-1.5">{d.path.replaceAll('_', ' ')}</td>
                  <td className="px-3 [overflow-wrap:anywhere] py-1.5 text-muted">{valueText(d.before)}</td>
                  <td className="px-3 [overflow-wrap:anywhere] py-1.5">{valueText(d.after)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Modal>
  )
}
