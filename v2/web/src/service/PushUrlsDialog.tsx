import { Button, Modal } from '../ui'
import { PushUrl } from './PushUrl'
import type { Service } from './service'

/** A new host's push check addresses, shown this once. */
export function PushUrlsDialog({ name, services, onDone }: { name: string; services: Service[]; onDone: () => void }) {
  return (
    <Modal
      open
      onClose={onDone}
      title={`${name} was added`}
      footer={
        <Button variant="primary" onClick={onDone}>
          Done
        </Button>
      }
    >
      <div className="space-y-5">
        {services.map(
          (s) =>
            s.push?.path && (
              <section key={s.id} aria-label={s.name} className="space-y-2">
                <h3 className="text-sm font-semibold">{s.name}</h3>
                <PushUrl path={s.push.path} />
              </section>
            ),
        )}
      </div>
    </Modal>
  )
}
