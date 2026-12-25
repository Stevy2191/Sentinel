/** How far back a graph goes. */
export const SPANS = [
  { hours: 1, label: '1 h', name: 'last hour' },
  { hours: 6, label: '6 h', name: 'last 6 hours' },
  { hours: 24, label: '24 h', name: 'last 24 hours' },
  { hours: 168, label: '7 d', name: 'last 7 days' },
  { hours: 720, label: '30 d', name: 'last 30 days' },
]

/** For values that are kept long. */
export const LONG_SPANS = [...SPANS, { hours: 8760, label: '1 y', name: 'last year' }]
