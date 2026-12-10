import { useState } from 'react'
import { Button, Checkbox, Modal, Select, Table, Tabs, TextInput, useToast, type Column } from './ui'
import { applyTheme, storedTheme, type ThemeChoice } from './theme/theme'
import { DEMO_HOSTS, type DemoHost } from './demo-data'

const STATUS = {
  up: 'text-ok',
  warning: 'text-warn',
  down: 'text-crit',
} as const

const COLUMNS: Column<DemoHost>[] = [
  { key: 'name', header: 'Name', sortValue: (h) => h.name, render: (h) => <span className="font-medium">{h.name}</span> },
  { key: 'site', header: 'Site', sortValue: (h) => h.site },
  { key: 'role', header: 'Role', sortValue: (h) => h.role },
  {
    key: 'status',
    header: 'Status',
    sortValue: (h) => ['down', 'warning', 'up'].indexOf(h.status),
    render: (h) => <span className={STATUS[h.status]}>● {h.status}</span>,
  },
  { key: 'problems', header: 'Problems', align: 'right', sortValue: (h) => h.problems },
  { key: 'cpu', header: 'CPU', align: 'right', sortValue: (h) => h.cpu, render: (h) => (h.cpu == null ? '—' : `${h.cpu} %`) },
]

type Tab = 'table' | 'forms' | 'feedback'

/** UI kit gallery: every phase 0 component, in both themes. */
export function App() {
  const [tab, setTab] = useState<Tab>('table')
  const [theme, setTheme] = useState<ThemeChoice>(storedTheme())
  const [modal, setModal] = useState(false)
  const [address, setAddress] = useState('')
  const [loading, setLoading] = useState(false)
  const toast = useToast()

  const addressError = address && !/^[\w.:-]+$/.test(address) ? 'Use a host name or an IP address.' : undefined

  return (
    <div className="flex h-full flex-col gap-4 p-6">
      <header className="flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold">Sentinel UI kit</h1>
          <p className="text-sm text-muted">Phase 0 building blocks for every Sentinel 2 page.</p>
        </div>
        <div className="w-48">
          <Select
            label="Theme"
            value={theme}
            onChange={(e) => {
              const t = e.target.value as ThemeChoice
              setTheme(t)
              applyTheme(t)
            }}
            options={[
              { value: 'dark', label: 'Dark' },
              { value: 'light', label: 'Light' },
              { value: 'system', label: 'Follow my computer' },
            ]}
          />
        </div>
      </header>

      <div className="flex min-h-0 flex-1 flex-col">
        <Tabs
          label="Components"
          value={tab}
          onChange={setTab}
          items={[
            { key: 'table', label: 'Table', count: DEMO_HOSTS.length },
            { key: 'forms', label: 'Forms and modal' },
            { key: 'feedback', label: 'Toasts' },
          ]}
        >
          {tab === 'table' && (
            <div className="flex h-[calc(100vh-12rem)] flex-col gap-3">
              <div className="flex gap-2">
                <Button size="sm" onClick={() => setLoading((l) => !l)}>
                  {loading ? 'Show rows' : 'Show loading'}
                </Button>
              </div>
              <div className="min-h-0 flex-1">
                <Table
                  label="Hosts"
                  columns={COLUMNS}
                  rows={DEMO_HOSTS}
                  rowKey={(h) => h.name}
                  loading={loading}
                  initialSort={{ key: 'status', dir: 'asc' }}
                  onRowClick={(h) => toast.push({ kind: 'info', title: `Open ${h.name}` })}
                />
              </div>
            </div>
          )}
          {tab === 'forms' && (
            <div className="max-w-md space-y-4">
              <Button variant="primary" onClick={() => setModal(true)}>
                Add device
              </Button>
            </div>
          )}
          {tab === 'feedback' && (
            <div className="flex gap-2">
              <Button onClick={() => toast.push({ kind: 'success', title: 'Device added', detail: 'core-sw-03 is being checked now.' })}>
                Success
              </Button>
              <Button onClick={() => toast.push({ kind: 'info', title: 'Check scheduled' })}>Info</Button>
              <Button
                variant="danger"
                onClick={() => toast.push({ kind: 'error', title: 'Could not reach 10.20.4.1', detail: 'No SNMP answer after 3 tries.' })}
              >
                Error
              </Button>
            </div>
          )}
        </Tabs>
      </div>

      <Modal
        open={modal}
        onClose={() => setModal(false)}
        title="Add device"
        description="Sentinel checks the address, then lets you pick what to monitor."
        footer={
          <>
            <Button onClick={() => setModal(false)}>Cancel</Button>
            <Button
              variant="primary"
              disabled={!address || Boolean(addressError)}
              onClick={() => {
                setModal(false)
                toast.push({ kind: 'success', title: `Added ${address}` })
                setAddress('')
              }}
            >
              Add and check
            </Button>
          </>
        }
      >
        <div className="space-y-4">
          <TextInput
            label="Address"
            required
            placeholder="core-sw-03 or 10.20.4.1"
            value={address}
            onChange={(e) => setAddress(e.target.value)}
            error={addressError}
            help="Host name or IP address."
          />
          <Select
            label="Site"
            options={[
              { value: 'hq', label: 'HQ' },
              { value: 'annex', label: 'Annex' },
            ]}
          />
          <Checkbox label="Ping it as well" help="Adds a reachability check every minute." defaultChecked />
        </div>
      </Modal>
    </div>
  )
}
