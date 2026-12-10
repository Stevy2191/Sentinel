// Sample rows for the UI kit page. Generic names only.
export interface DemoHost {
  name: string
  site: string
  role: string
  status: 'up' | 'warning' | 'down'
  problems: number
  cpu: number | null
}

export const DEMO_HOSTS: DemoHost[] = [
  { name: 'core-sw-01', site: 'HQ', role: 'Core switch', status: 'up', problems: 0, cpu: 12 },
  { name: 'core-sw-02', site: 'HQ', role: 'Core switch', status: 'warning', problems: 1, cpu: 71 },
  { name: 'fw-01', site: 'HQ', role: 'Firewall', status: 'up', problems: 0, cpu: 23 },
  { name: 'annex-sw-01', site: 'Annex', role: 'Access switch', status: 'down', problems: 2, cpu: null },
  { name: 'ahv-01', site: 'HQ', role: 'Hypervisor', status: 'up', problems: 0, cpu: 38 },
  { name: 'web-03', site: 'HQ', role: 'Server', status: 'up', problems: 0, cpu: 9 },
  { name: 'ups-02', site: 'Annex', role: 'UPS', status: 'warning', problems: 1, cpu: null },
  { name: 'ap-lobby-1', site: 'Library', role: 'Access point', status: 'up', problems: 0, cpu: 4 },
]
