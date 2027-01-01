import type { ComponentType } from 'react'
import type { Permission } from '../api/types'

export interface PageDef {
  path: string
  title: string
  /** Sidebar group; pages without one are reached some other way. */
  group?: NavGroup
  /** Path of the page this is a detail of, for the "where you are" line. */
  parent?: string
  /** Help article (a file name in v2/help without .md) the "?" opens. */
  help: string
  /** Shown only to people who hold this. */
  permission?: Permission
  /** Shown only to administrators. */
  admin?: boolean
  /** The page itself; until it is built, a short "being built" note shows. */
  load?: () => Promise<ComponentType>
}

export type NavGroup = 'Monitor' | 'Visualize' | 'Reports' | 'Tools' | 'Configure' | 'Alerting' | 'Admin' | 'Help'
export const NAV_GROUPS: NavGroup[] = ['Monitor', 'Visualize', 'Reports', 'Tools', 'Configure', 'Alerting', 'Admin', 'Help']

/** Every page with a place in the shell. Later phases add their own here;
 * don't list a page before its phase. */
export const PAGES: PageDef[] = [
  { path: '/', title: 'Overview', group: 'Monitor', help: 'overview', load: async () => (await import('../pages/Overview')).Overview },
  { path: '/problems', title: 'Problems', group: 'Monitor', help: 'problems', load: async () => (await import('../pages/Problems')).Problems },
  { path: '/problems/:id', title: 'Problem', parent: '/problems', help: 'problem-page', load: async () => (await import('../pages/ProblemDetail')).ProblemDetail },
  { path: '/hosts', title: 'Hosts', group: 'Monitor', help: 'lists-and-live-updates', load: async () => (await import('../pages/Hosts')).Hosts },
  { path: '/hosts/agents', title: 'Agents', parent: '/hosts', help: 'agents', load: async () => (await import('../pages/Agents')).Agents },
  { path: '/hosts/reached-through', title: 'Reached through?', parent: '/hosts', help: 'parents-found-for-you', permission: 'inventory.edit', load: async () => (await import('../pages/FoundParents')).FoundParents },
  { path: '/hosts/retired', title: 'Retired?', parent: '/hosts', help: 'retired-hosts', permission: 'inventory.edit', load: async () => (await import('../pages/RetiredHosts')).RetiredHosts },
  { path: '/hosts/:id', title: 'Host', parent: '/hosts', help: 'host-page', load: async () => (await import('../pages/HostDetail')).HostDetail },
  { path: '/hosts/:id/checks/new', title: 'Add a check', parent: '/hosts', help: 'files-and-folders', permission: 'inventory.edit', load: async () => (await import('../pages/AddCheck')).AddCheck },
  { path: '/hosts/:id/ports/:port', title: 'Port', parent: '/hosts', help: 'ports', load: async () => (await import('../pages/PortDetail')).PortDetail },
  { path: '/services', title: 'Services', group: 'Monitor', help: 'lists-and-live-updates', load: async () => (await import('../pages/Services')).Services },
  { path: '/services/:id', title: 'Service', parent: '/hosts', help: 'service-page', load: async () => (await import('../pages/ServiceDetail')).ServiceDetail },
  { path: '/virtualization', title: 'Virtualization', group: 'Monitor', help: 'virtualization', load: async () => (await import('../pages/Virtualization')).Virtualization },
  { path: '/outside', title: 'Outside services', group: 'Monitor', help: 'outside-services', load: async () => (await import('../pages/OutsideServices')).OutsideServices },
  { path: '/outside/:host/route', title: 'Route', parent: '/outside', help: 'outside-services', load: async () => (await import('../pages/OutsideRoute')).OutsideRoute },
  { path: '/downtimes', title: 'Downtimes', group: 'Monitor', help: 'downtime', load: async () => (await import('../pages/Downtimes')).Downtimes },
  { path: '/downtimes/calendar', title: 'Calendar', parent: '/downtimes', help: 'downtime', load: async () => (await import('../pages/DowntimeCalendar')).DowntimeCalendar },
  { path: '/dashboards', title: 'Dashboards', group: 'Visualize', help: 'surveillance', load: async () => (await import('../pages/Dashboards')).Dashboards },
  { path: '/map', title: 'Network map', group: 'Visualize', help: 'network-map', load: async () => (await import('../pages/NetworkMap')).NetworkMap },
  { path: '/maps', title: 'Maps', group: 'Visualize', help: 'maps', load: async () => (await import('../pages/Maps')).Maps },
  { path: '/sites', title: 'Sites', group: 'Visualize', help: 'sites', load: async () => (await import('../pages/Sites')).Sites },
  { path: '/sites/:id', title: 'Site', parent: '/sites', help: 'sites', load: async () => (await import('../pages/SiteDetail')).SiteDetail },
  { path: '/graphs', title: 'Graphs', group: 'Visualize', help: 'graphs', load: async () => (await import('../pages/Graphs')).Graphs },
  { path: '/latency', title: 'Latency', group: 'Visualize', help: 'latency', load: async () => (await import('../pages/Latency')).Latency },
  { path: '/latency/:id', title: 'Latency target', parent: '/latency', help: 'latency', load: async () => (await import('../pages/LatencyTarget')).LatencyTarget },
  { path: '/reports', title: 'Reports', group: 'Reports', help: 'reports', load: async () => (await import('../pages/Reports')).Reports },
  { path: '/reports/saved/new', title: 'New report', parent: '/reports', help: 'reports', permission: 'reports.manage', load: async () => (await import('../pages/ReportSetup')).ReportSetup },
  { path: '/reports/saved/:id', title: 'Saved report', parent: '/reports', help: 'reports', load: async () => (await import('../pages/ReportSetup')).ReportSetup },
  { path: '/reports/:id', title: 'Report', parent: '/reports', help: 'incident-reports', load: async () => (await import('../pages/ReportDetail')).ReportDetail },
  { path: '/tools/find', title: 'Find a device', group: 'Tools', help: 'find-a-device', load: async () => (await import('../pages/FindDevice')).FindDevice },
  { path: '/tools/find/jacks', title: 'Wall jacks', parent: '/tools/find', help: 'wall-jacks', load: async () => (await import('../pages/WallJacks')).WallJacks },
  { path: '/tools/network', title: 'Network tools', group: 'Tools', help: 'network-tools', permission: 'tools.use', load: async () => (await import('../pages/NetworkTools')).NetworkTools },
  { path: '/tools/addresses', title: 'Address use', group: 'Tools', help: 'address-use', load: async () => (await import('../pages/AddressUse')).AddressUse },
  { path: '/tools/addresses/:subnet', title: 'Subnet', parent: '/tools/addresses', help: 'address-use', load: async () => (await import('../pages/SubnetDetail')).SubnetDetail },
  { path: '/tools/configs', title: 'Config backup', group: 'Tools', help: 'config-backup', load: async () => (await import('../pages/ConfigBackup')).ConfigBackup },
  { path: '/config/hosts/new', title: 'Add host', parent: '/hosts', help: 'add-a-device', permission: 'inventory.edit', load: async () => (await import('../pages/AddHost')).AddHost },
  { path: '/config/hosts/several', title: 'Add several hosts', parent: '/config/hosts/new', help: 'add-several', permission: 'inventory.edit', load: async () => (await import('../pages/AddSeveral')).AddSeveral },
  { path: '/config/discovery', title: 'Discovery', group: 'Configure', help: 'discovery', permission: 'inventory.edit', load: async () => (await import('../pages/Discovery')).Discovery },
  { path: '/config/nagios', title: 'Nagios import', parent: '/config/hosts/new', help: 'moving-from-nagios', permission: 'settings.manage', load: async () => (await import('../pages/NagiosImport')).NagiosImport },
  { path: '/config/nagios/compare', title: 'Nagios side by side', parent: '/config/nagios', help: 'moving-from-nagios', permission: 'settings.manage', load: async () => (await import('../pages/NagiosCompare')).NagiosCompare },
  { path: '/config/folders', title: 'Folders and sites', group: 'Configure', help: 'folders-and-sites', load: async () => (await import('../pages/Folders')).Folders },
  { path: '/config/rules', title: 'Thresholds and settings', group: 'Configure', help: 'thresholds-and-settings', load: async () => (await import('../pages/Rules')).Rules },
  { path: '/config/tags', title: 'Tags and labels', group: 'Configure', help: 'tags-and-labels', load: async () => (await import('../pages/Tags')).Tags },
  { path: '/config/credentials', title: 'Credentials', group: 'Configure', help: 'credentials', permission: 'credentials.manage', load: async () => (await import('../pages/Credentials')).Credentials },
  { path: '/config/profiles', title: 'Device profiles', group: 'Configure', help: 'device-profiles', load: async () => (await import('../pages/DeviceProfiles')).DeviceProfiles },
  { path: '/config/snmp-checks', title: 'Custom SNMP checks', group: 'Configure', help: 'custom-snmp-checks', permission: 'settings.manage', load: async () => (await import('../pages/SnmpChecks')).SnmpChecks },
  { path: '/config/snmp-checks/tree', title: 'SNMP tree', parent: '/config/snmp-checks', help: 'custom-snmp-checks', load: async () => (await import('../pages/SnmpTree')).SnmpTree },
  { path: '/config/integrations', title: 'Integrations', group: 'Configure', help: 'alert-channels', permission: 'settings.manage', load: async () => (await import('../pages/Integrations')).Integrations },
  { path: '/config/integrations/channels', title: 'Alert channels', parent: '/config/integrations', help: 'alert-channels', permission: 'settings.manage', load: async () => (await import('../pages/AlertChannels')).AlertChannels },
  { path: '/config/integrations/zoho-desk', title: 'Zoho Desk', parent: '/config/integrations', help: 'zoho-desk', permission: 'settings.manage', load: async () => (await import('../pages/ZohoDesk')).ZohoDesk },
  { path: '/config/integrations/webhooks', title: 'Webhooks', parent: '/config/integrations', help: 'webhooks', permission: 'settings.manage', load: async () => (await import('../pages/Webhooks')).Webhooks },
  { path: '/config/integrations/mcp', title: 'AI assistants', parent: '/config/integrations', help: 'ai-assistants', admin: true, load: async () => (await import('../pages/Assistants')).Assistants },
  { path: '/alerting/actions', title: 'Actions', group: 'Alerting', help: 'alerts', permission: 'settings.manage', load: async () => (await import('../pages/Actions')).Actions },
  { path: '/alerting/media', title: 'Users and media', group: 'Alerting', help: 'alerts', permission: 'users.manage', load: async () => (await import('../pages/UsersMedia')).UsersMedia },
  { path: '/alerting/on-call', title: 'On-call', group: 'Alerting', help: 'on-call', permission: 'settings.manage', load: async () => (await import('../pages/OnCall')).OnCall },
  { path: '/alerting/log', title: 'Delivery log', group: 'Alerting', help: 'alerts', permission: 'settings.manage', load: async () => (await import('../pages/DeliveryLog')).DeliveryLog },
  { path: '/admin/users', title: 'Users and roles', group: 'Admin', help: 'users-and-roles', permission: 'users.manage', load: async () => (await import('../pages/Users')).Users },
  { path: '/admin/auth', title: 'Authentication', group: 'Admin', help: 'local-accounts', permission: 'settings.manage', load: async () => (await import('../pages/Authentication')).Authentication },
  { path: '/admin/tokens', title: 'API tokens', group: 'Admin', help: 'api-tokens', admin: true, load: async () => (await import('../pages/Tokens')).Tokens },
  { path: '/admin/audit', title: 'Audit log', group: 'Admin', help: 'audit-log', permission: 'audit.view', load: async () => (await import('../pages/Audit')).Audit },
  { path: '/admin/versions', title: 'Earlier versions', group: 'Admin', help: 'earlier-versions', admin: true, load: async () => (await import('../pages/EarlierVersions')).EarlierVersions },
  { path: '/admin/backups', title: 'Backups', group: 'Admin', help: 'backups', admin: true, load: async () => (await import('../pages/Backups')).Backups },
  { path: '/admin/system', title: 'System health', group: 'Admin', help: 'system-health', permission: 'settings.manage', load: async () => (await import('../pages/System')).System },
  { path: '/admin/settings', title: 'Settings', group: 'Admin', help: 'settings', permission: 'settings.manage', load: async () => (await import('../pages/Settings')).Settings },
  { path: '/help', title: 'Help wiki', group: 'Help', help: 'getting-around', load: async () => (await import('../pages/HelpHome')).HelpHome },
  { path: '/help/new', title: 'New article', parent: '/help', help: 'your-own-articles', permission: 'settings.manage', load: async () => (await import('../pages/HelpEditor')).HelpEditor },
  { path: '/help/:article/edit', title: 'Edit article', parent: '/help', help: 'your-own-articles', permission: 'settings.manage', load: async () => (await import('../pages/HelpEditor')).HelpEditor },
  { path: '/help/:article', title: 'Article', parent: '/help', help: 'getting-around', load: async () => (await import('../pages/HelpArticlePage')).HelpArticlePage },
  { path: '/about', title: 'About', group: 'Help', help: 'about-sentinel', load: async () => (await import('../pages/About')).About },
  { path: '/profile', title: 'Your profile', help: 'your-profile', load: async () => (await import('../pages/Profile')).Profile },
]

/** The page in the sidebar that a page belongs to: itself, or the nearest one above it. */
export function menuPageOf(page: PageDef | undefined): PageDef | undefined {
  if (!page || page.group) return page
  return menuPageOf(PAGES.find((p) => p.path === page.parent))
}

/** The sidebar group a page belongs to; a detail page has its parent's. */
export const groupOf = (page: PageDef | undefined): NavGroup | undefined => menuPageOf(page)?.group

/** What the shell knows about the current route (react-router `handle`). */
export interface PageHandle {
  page: PageDef
}
