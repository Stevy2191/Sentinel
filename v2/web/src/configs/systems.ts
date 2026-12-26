/** Whose configurations Sentinel can copy. */
export const SYSTEMS: Record<string, string> = {
  cisco_ios: 'Cisco IOS and IOS-XE',
  fortigate: 'FortiGate',
  edgeswitch: 'EdgeSwitch',
  fortiswitch: 'FortiSwitch',
}
export const systemName = (key: string | null) => (key ? (SYSTEMS[key] ?? key) : '—')
