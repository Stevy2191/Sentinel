import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { PORT_ROLES } from '../inventory/settings'
import { Button, Modal, Select, useToast } from '../ui'
import { portCheck, type Port } from './ports'

const LEAVE = 'leave'
const AUTOMATIC = 'automatic'
/** Changes on their way at once. */
const AT_ONCE = 4

/** Changes what several ports are for, and whether they alert. */
export function PortsDialog({ host, ports, onClose, onDone }: { host: number; ports: Port[]; onClose: () => void; onDone: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [role, setRole] = useState(LEAVE)
  const [alerts, setAlerts] = useState(LEAVE)
  const losing = alerts === 'off' ? ports.filter((p) => p.service_id !== null).length : 0
  const change = async (p: Port) => {
    if (role !== LEAVE) await api('PUT', `/hosts/${host}/ports/${p.id}/role`, { role: role === AUTOMATIC ? null : role })
    if (alerts === 'on' && p.service_id === null) await api('POST', `/hosts/${host}/services`, portCheck(p))
    if (alerts === 'off' && p.service_id !== null) await api('DELETE', `/services/${p.service_id}`)
  }
  const save = useMutation({
    mutationFn: async () => {
      const failed: string[] = []
      const left = [...ports]
      const work = async () => {
        for (let p = left.shift(); p; p = left.shift()) {
          const name = p.name
          await change(p).catch((e: Error) => failed.push(`${name}: ${e.message}`))
        }
      }
      await Promise.all(Array.from({ length: AT_ONCE }, work))
      return failed
    },
    onSuccess: async (failed) => {
      await client.invalidateQueries()
      const changed = ports.length - failed.length
      if (failed.length > 0) toast.push({ kind: 'error', title: `${failed.length} of ${ports.length} ports could not be changed`, detail: failed.slice(0, 3).join(' ') })
      else toast.push({ kind: 'success', title: changed === 1 ? '1 port changed' : `${changed} ports changed` })
      onDone()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={ports.length === 1 ? 'Change 1 port' : `Change ${ports.length} ports`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={role === LEAVE && alerts === LEAVE} onClick={() => save.mutate()}>
            Change
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Select
          label="Role"
          value={role}
          onChange={(e) => setRole(e.target.value)}
          options={[{ value: LEAVE, label: 'Leave as it is' }, { value: AUTOMATIC, label: 'Automatic' }, ...Object.entries(PORT_ROLES).map(([value, label]) => ({ value, label }))]}
        />
        <Select
          label="Alerts"
          value={alerts}
          onChange={(e) => setAlerts(e.target.value)}
          options={[
            { value: LEAVE, label: 'Leave as they are' },
            { value: 'on', label: 'On' },
            { value: 'off', label: 'Off' },
          ]}
          help={losing > 0 ? `Deletes ${losing === 1 ? '1 check' : `${losing} checks`} with ${losing === 1 ? 'its' : 'their'} settings. The traffic graphs stay.` : undefined}
        />
      </div>
    </Modal>
  )
}
