// Theme choice: dark (default), light, or follow the computer. Stored per
// browser here; the server-side per-user setting arrives with accounts.
export type ThemeChoice = 'dark' | 'light' | 'system'

const KEY = 'sentinel.theme'

export function storedTheme(): ThemeChoice {
  const v = localStorage.getItem(KEY)
  return v === 'light' || v === 'system' ? v : 'dark'
}

export function resolveTheme(choice: ThemeChoice): 'dark' | 'light' {
  if (choice !== 'system') return choice
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'
}

export function applyTheme(choice: ThemeChoice): void {
  localStorage.setItem(KEY, choice)
  document.documentElement.dataset.theme = resolveTheme(choice)
}
