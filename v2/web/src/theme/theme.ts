// Theme choice: dark (default), light, or follow the computer. This
// browser's copy, so the first paint is right before anyone is signed in; the
// signed-in user's own choice lives in their preferences (src/prefs).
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

/** Re-applies "follow my computer" when the computer switches. */
export function watchSystemTheme(): () => void {
  const mq = window.matchMedia('(prefers-color-scheme: light)')
  const onChange = () => {
    if (storedTheme() === 'system') applyTheme('system')
  }
  mq.addEventListener('change', onChange)
  return () => mq.removeEventListener('change', onChange)
}
