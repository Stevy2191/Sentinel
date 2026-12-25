import type { NavGroup } from './pages'

/** One line drawing per sidebar group, on a 20 x 20 grid. */
const SHAPES: Record<NavGroup, string> = {
  Monitor: 'M2.5 10.5h3.2l2.3-6 4 11 2.3-5h3.2',
  Visualize: 'M3 3h5.5v7H3zM11.5 3H17v4h-5.5zM11.5 10H17v7h-5.5zM3 13h5.5v4H3z',
  Tools: 'M15.8 5.4 13 8.2 11.8 7 14.6 4.2a3.8 3.8 0 0 0-5 5L3.6 15a1.3 1.3 0 0 0 1.9 1.9l5.9-5.9a3.8 3.8 0 0 0 4.4-5.6z',
  Configure: 'M3 5.5h6M13 5.5h4M11 3.5v4M3 10h2M9 10h8M7 8v4M3 14.5h7M14 14.5h3M12 12.5v4',
  Alerting: 'M10 3a4.5 4.5 0 0 0-4.5 4.5c0 4.5-2 6-2 6h13s-2-1.5-2-6A4.5 4.5 0 0 0 10 3zM8.3 16.5a2 2 0 0 0 3.4 0',
  Admin: 'M10 2.5 16 5v4.5c0 4-2.6 6.6-6 8-3.4-1.4-6-4-6-8V5zM7.5 10l1.8 1.8L12.8 8',
  Help: 'M10 17.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15zM7.8 7.8a2.2 2.2 0 1 1 3.4 1.8c-.8.5-1.2.9-1.2 1.8M10 14v.1',
}

export function NavIcon({ group, className }: { group: NavGroup; className?: string }) {
  return (
    <svg aria-hidden viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className={className}>
      <path d={SHAPES[group]} />
    </svg>
  )
}
