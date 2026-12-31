import { useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { canEverywhere, useMe } from '../auth/session'
import { AddedTab } from '../discovery/AddedTab'
import { CertificatesTab } from '../discovery/CertificatesTab'
import { ChangesTab } from '../discovery/ChangesTab'
import { useChanged, useFound, type Scan } from '../discovery/discovery'
import { Inbox } from '../discovery/Inbox'
import { PoliciesDialog } from '../discovery/PoliciesDialog'
import { RulesDialog } from '../discovery/RulesDialog'
import { ScanDialog } from '../discovery/ScanDialog'
import { ScansTab } from '../discovery/ScansTab'
import { Button, Tabs } from '../ui'

const TABS = ['inbox', 'scans', 'added', 'certificates', 'changes', 'ignored'] as const
type Tab = (typeof TABS)[number]

/** Devices that scans found, and what changed on those that are hosts. */
export function Discovery() {
  const [params, setParams] = useSearchParams()
  const tab: Tab = TABS.find((t) => t === params.get('tab')) ?? 'inbox'
  const show = (t: Tab) => setParams(t === 'inbox' ? {} : { tab: t }, { replace: true, flushSync: true })
  const [editing, setEditing] = useState<Scan | 'new' | null>(params.has('new') ? 'new' : null)
  const [policies, setPolicies] = useState(false)
  const [rules, setRules] = useState(false)
  const me = useMe()
  // Scans reach every site.
  const mayScan = canEverywhere(me, 'inventory.edit') && me.access.scope.length === 0
  const found = useFound(false)
  const changed = useChanged()
  const changes = changed.data?.reduce((n, c) => n + c.new + c.gone, 0)
  const close = () => {
    setEditing(null)
    if (params.has('new')) show(tab)
  }
  return (
    <div className="flex flex-col gap-4 md:h-full">
      <PageHeader
        title="Discovery"
        actions={
          mayScan && (
            <>
              <Button onClick={() => setRules(true)}>Add automatically</Button>
              <Button onClick={() => setPolicies(true)}>Detection policies</Button>
              <Button variant="primary" onClick={() => setEditing('new')}>
                Scan subnets
              </Button>
            </>
          )
        }
      />
      <Tabs
        label="Discovery"
        fill
        value={tab}
        onChange={show}
        items={[
          { key: 'inbox', label: 'Inbox', count: found.data?.length || undefined },
          ...(mayScan ? [{ key: 'scans' as const, label: 'Scans' }, { key: 'added' as const, label: 'Added automatically' }, { key: 'certificates' as const, label: 'Certificates' }] : []),
          { key: 'changes', label: 'Service changes', count: changes || undefined },
          { key: 'ignored', label: 'Ignored' },
        ]}
      >
        {tab === 'inbox' && <Inbox key="inbox" onScan={mayScan ? () => setEditing('new') : undefined} />}
        {tab === 'scans' && mayScan && <ScansTab onEdit={setEditing} onNew={() => setEditing('new')} />}
        {tab === 'added' && mayScan && <AddedTab onRules={() => setRules(true)} />}
        {tab === 'certificates' && mayScan && <CertificatesTab onScan={() => setEditing('new')} />}
        {tab === 'changes' && <ChangesTab />}
        {tab === 'ignored' && <Inbox key="ignored" ignored onScan={mayScan ? () => setEditing('new') : undefined} />}
      </Tabs>
      {editing && mayScan && (
        <ScanDialog
          scan={editing === 'new' ? undefined : editing}
          onClose={close}
          onStarted={() => {
            setEditing(null)
            show('scans')
          }}
        />
      )}
      {rules && <RulesDialog onClose={() => setRules(false)} />}
      {policies && <PoliciesDialog onClose={() => setPolicies(false)} />}
    </div>
  )
}
