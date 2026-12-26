import { useState } from 'react'
import { ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { requestOf, useForgetSubnet, useSaveSubnet, type Subnet, type SubnetRequest } from './addresses'

const NEW: SubnetRequest = { network: '', name: '', vlan: null, folder_id: null, dhcp_first: null, dhcp_last: null, hidden: false }

/** What a person knows about a subnet; without one, a new one. */
export function SubnetDialog({ subnet, onClose, onGone }: { subnet?: Subnet; onClose: (network?: string) => void; onGone?: () => void }) {
  const [draft, setDraft] = useState<SubnetRequest>(subnet ? requestOf(subnet) : NEW)
  const [vlan, setVlan] = useState(String(draft.vlan ?? ''))
  const folders = useFolders()
  const save = useSaveSubnet()
  const forget = useForgetSubnet()
  const set = (change: Partial<SubnetRequest>) => setDraft((d) => ({ ...d, ...change }))
  const fields = save.error instanceof ApiError ? Object.keys(save.error.fields) : []
  const found = subnet && !subnet.named ? subnet.name : ''
  const lone = !!subnet?.written && subnet.routers.length === 0
  return (
    <Modal
      open
      onClose={() => onClose()}
      title={subnet ? `Subnet ${subnet.network}` : 'Add a subnet'}
      description={subnet ? undefined : 'Subnets of your routers and firewalls are in the list by themselves. Add one that Sentinel cannot read.'}
      footer={
        <>
          {lone && (
            <Button className="mr-auto" variant="danger" busy={forget.isPending} onClick={() => forget.mutate(subnet.network, { onSuccess: onGone })}>
              Delete
            </Button>
          )}
          <Button onClick={() => onClose()}>Cancel</Button>
          <Button variant="primary" type="submit" form="subnet" busy={save.isPending}>
            {subnet ? 'Save' : 'Add subnet'}
          </Button>
        </>
      }
    >
      <form
        id="subnet"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate({ ...draft, vlan: vlan.trim() ? Number(vlan) : null }, { onSuccess: () => onClose(draft.network.trim()) })
        }}
      >
        {!subnet && <TextInput label="Subnet" required placeholder="10.20.50.0/24" value={draft.network} onChange={(e) => set({ network: e.target.value })} error={fieldError(save.error, 'network')} />}
        <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
          <TextInput label="Name" maxLength={100} placeholder={found || 'Office'} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={fieldError(save.error, 'name')} />
          <TextInput label="VLAN" type="number" min={1} max={4094} placeholder={subnet?.vlan_from !== 'person' && subnet?.vlan ? String(subnet.vlan) : ''} value={vlan} onChange={(e) => setVlan(e.target.value)} error={fieldError(save.error, 'vlan')} />
        </div>
        <Select
          label="Site or folder"
          value={String(draft.folder_id ?? '')}
          onChange={(e) => set({ folder_id: e.target.value ? Number(e.target.value) : null })}
          options={[{ value: '', label: subnet?.folder && !subnet.folder_set ? `As found: ${subnet.folder}` : 'As found' }, ...(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))]}
          error={fieldError(save.error, 'folder_id')}
        />
        <fieldset className="space-y-2">
          <legend className="text-sm font-medium">Addresses that DHCP hands out</legend>
          <div className="grid gap-4 sm:grid-cols-2">
            <TextInput label="First" value={draft.dhcp_first ?? ''} onChange={(e) => set({ dhcp_first: e.target.value || null })} error={fieldError(save.error, 'dhcp_first')} />
            <TextInput label="Last" value={draft.dhcp_last ?? ''} onChange={(e) => set({ dhcp_last: e.target.value || null })} error={fieldError(save.error, 'dhcp_last')} />
          </div>
          <p className="text-sm text-muted">Sentinel then says when nearly all of them are in use.</p>
        </fieldset>
        {subnet && <Checkbox label="Hide it from the list" checked={draft.hidden} onChange={(e) => set({ hidden: e.target.checked })} />}
        <FormError error={save.error} shown={fields} />
        {forget.isError && <FormError error={forget.error} />}
      </form>
    </Modal>
  )
}
