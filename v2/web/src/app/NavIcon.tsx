import type { NavGroup } from './pages'

export type MenuIcon = NavGroup | 'reach' | 'services' | 'utilities' | 'history' | 'checking' | 'thresholds' | 'access' | 'general'

/** One line drawing per group of a menu, on a 20 x 20 grid. */
const SHAPES: Record<MenuIcon, string> = {
  Monitor: 'M2.5 10.5h3.2l2.3-6 4 11 2.3-5h3.2',
  Visualize: 'M3 3h5.5v7H3zM11.5 3H17v4h-5.5zM11.5 10H17v7h-5.5zM3 13h5.5v4H3z',
  Reports: 'M5 2.5h7l3.5 3.5v11.5H5zM11.8 2.7V6.2h3.5M7.8 10h5M7.8 13.5h5',
  Tools: 'M15.8 5.4 13 8.2 11.8 7 14.6 4.2a3.8 3.8 0 0 0-5 5L3.6 15a1.3 1.3 0 0 0 1.9 1.9l5.9-5.9a3.8 3.8 0 0 0 4.4-5.6z',
  Configure: 'M3 5.5h6M13 5.5h4M11 3.5v4M3 10h2M9 10h8M7 8v4M3 14.5h7M14 14.5h3M12 12.5v4',
  Alerting: 'M10 3a4.5 4.5 0 0 0-4.5 4.5c0 4.5-2 6-2 6h13s-2-1.5-2-6A4.5 4.5 0 0 0 10 3zM8.3 16.5a2 2 0 0 0 3.4 0',
  Admin: 'M10 2.5 16 5v4.5c0 4-2.6 6.6-6 8-3.4-1.4-6-4-6-8V5zM7.5 10l1.8 1.8L12.8 8',
  Help: 'M10 17.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15zM7.8 7.8a2.2 2.2 0 1 1 3.4 1.8c-.8.5-1.2.9-1.2 1.8M10 14v.1',
  reach: 'M10 11.2a1.2 1.2 0 1 0 0-2.4 1.2 1.2 0 0 0 0 2.4zM7 13a4.2 4.2 0 0 1 0-6M13 7a4.2 4.2 0 0 1 0 6M4.6 15.4a7.6 7.6 0 0 1 0-10.8M15.4 4.6a7.6 7.6 0 0 1 0 10.8',
  services: 'M3 3.5h14v5H3zM3 11.5h14v5H3zM6 6v.1M6 14v.1M10 6h4M10 14h4',
  utilities: 'M4.5 2.5h11v15h-11zM7 5.5h6v2.5H7zM7.5 11v.1M10 11v.1M12.5 11v.1M7.5 14v.1M10 14v.1M12.5 14v.1',
  history: 'M3.2 7.5a7.2 7.2 0 1 1-.4 3.5M3 3.5v4h4M10 6v4.3l2.8 1.7',
  checking: 'M10 17a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM10 6.2V10l2.6 1.6',
  thresholds: 'M3 14.5a7 7 0 1 1 14 0M10 14.5l3.4-4.6M5.5 14.5h.1M14.4 14.5h.1',
  access: 'M7 12.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM10.5 9H17v3M14 9v2.5',
  general: 'M3 5.5h14M3 10h14M3 14.5h9',
}

export function NavIcon({ of, className }: { of: MenuIcon; className?: string }) {
  return (
    <svg aria-hidden viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className}>
      <path d={SHAPES[of]} />
    </svg>
  )
}
