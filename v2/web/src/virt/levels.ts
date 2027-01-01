import type { SettingDef } from '../inventory/settings'

/** When a value of a hypervisor is a problem. Only its checks have these;
 * folders and rules do not. */
export const VIRT_LEVELS: SettingDef[] = [
  { key: 'levels.virt_storage_pct', name: 'Space used', about: '', kind: 'levels', unit: '%', side: 'high', fills: true },
  { key: 'levels.virt_node_cpu_pct', name: 'CPU', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.virt_node_memory_pct', name: 'Memory', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.virt_node_disk_pct', name: 'Disk used', about: '', kind: 'levels', unit: '%', side: 'high', fills: true },
  { key: 'levels.virt_vm_cpu_pct', name: 'CPU', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.virt_vm_memory_pct', name: 'Memory', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.virt_vm_disk_pct', name: 'Disk used', about: '', kind: 'levels', unit: '%', side: 'high', fills: true },
]
