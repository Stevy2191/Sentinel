import { Link } from 'react-router'
import { FormError } from '../feedback/FormError'
import { Facts } from '../problems/Facts'
import { Button, Modal } from '../ui'
import { useDecide } from './use-decide'
import type { HostRef } from './virt'

interface SameDialogProps {
  what: 'machines' | 'nodes'
  id: number
  name: string
  host: HostRef
  /** What is the same. */
  by: 'name' | 'address' | null
  /** Where it is in the hypervisor. */
  facts: Array<[string, string]>
  onClose: () => void
}

/** Only the name or the address is the same: a person knows. */
export function SameDialog({ what, id, name, host, by, facts, onClose }: SameDialogProps) {
  const decide = useDecide(what, id, onClose)
  const say = (same: boolean) => decide.mutate({ host_id: host.id, same })
  const busy = (same: boolean) => decide.isPending && decide.variables.same === same
  return (
    <Modal
      open
      onClose={onClose}
      size="sm"
      title={`Is ${name} the host ${host.name}?`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button busy={busy(false)} disabled={decide.isPending} onClick={() => say(false)}>
            No, it is another one
          </Button>
          <Button variant="primary" busy={busy(true)} disabled={decide.isPending} onClick={() => say(true)}>
            Yes, the same
          </Button>
        </>
      }
    >
      <div className="space-y-4 text-sm">
        <p>
          {by ? `Only the ${by} is the same.` : 'Only the name or the address is the same.'} If you say yes, the host keeps its checks and its history, and also shows {what === 'nodes' ? 'what runs on it' : 'where it runs'}.
        </p>
        <Facts
          rows={[
            ...facts,
            [
              'In Sentinel',
              <Link key="host" to={`/hosts/${host.id}`} className="text-brand hover:underline">
                {host.name}
              </Link>,
            ],
          ]}
        />
        <FormError error={decide.error} />
      </div>
    </Modal>
  )
}
