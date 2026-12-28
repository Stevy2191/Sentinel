import { Button, Modal } from '../ui'
import { MonthTable } from './MonthTable'
import type { Port } from './ports'

/** Traffic by month of the ports someone ticked, added up. */
export function MonthsDialog({ host, ports, onClose }: { host: number; ports: Port[]; onClose: () => void }) {
  return (
    <Modal open onClose={onClose} title="Traffic by month" size="lg" footer={<Button onClick={onClose}>Close</Button>}>
      <div className="space-y-4">
        <p className="break-words text-sm text-muted">
          {ports.map((p) => p.name || p.long_name).join(', ')}
          {ports.length > 1 && ', added up'}
        </p>
        <MonthTable host={host} ports={ports.map((p) => p.id)} />
      </div>
    </Modal>
  )
}
