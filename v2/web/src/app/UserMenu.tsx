import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { useNavigate } from 'react-router'
import { useMe, useSignOut } from '../auth/session'
import { usePrefs } from '../prefs/prefs'
import type { ThemeChoice } from '../theme/theme'
import { cx, useToast } from '../ui'
import { initials } from './initials'

const THEMES: Array<{ value: ThemeChoice; label: string }> = [
  { value: 'dark', label: 'Dark' },
  { value: 'light', label: 'Light' },
  { value: 'system', label: 'Follow my computer' },
]

const ITEM = 'flex w-full items-center gap-2 rounded px-3 py-2 text-left text-sm hover:bg-raised focus-visible:bg-raised'

/** Who is signed in, their profile, the theme, and signing out. */
export function UserMenu() {
  const { user } = useMe()
  const { prefs, update } = usePrefs()
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const id = useId()
  const navigate = useNavigate()
  const signOut = useSignOut()
  const toast = useToast()
  const name = user.display_name || user.username

  const items = () => Array.from(box.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])

  useEffect(() => {
    if (!open) return
    items()[0]?.focus()
    const outside = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [open])

  const onKey = (e: KeyboardEvent) => {
    if (!open) return
    if (e.key === 'Tab') return setOpen(false)
    if (e.key === 'Escape') {
      setOpen(false)
      button.current?.focus()
      return
    }
    const all = items()
    const at = all.indexOf(document.activeElement as HTMLElement)
    const next =
      e.key === 'ArrowDown' ? (at + 1) % all.length
      : e.key === 'ArrowUp' ? (at - 1 + all.length) % all.length
      : e.key === 'Home' ? 0
      : e.key === 'End' ? all.length - 1
      : null
    if (next === null) return
    e.preventDefault()
    all[next]?.focus()
  }

  return (
    <div ref={box} className="relative" onKeyDown={onKey}>
      <button
        ref={button}
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label={`Your menu (${name})`}
        className="flex items-center gap-2 rounded-full pr-1 hover:text-brand"
      >
        <span aria-hidden className="flex h-8 w-8 items-center justify-center rounded-full bg-nav-active text-xs font-semibold text-fg">
          {initials(name)}
        </span>
        <span className="hidden max-w-40 truncate text-sm sm:block">{name.split(/\s+/)[0]}</span>
      </button>
      {open && (
        <div id={id} role="menu" aria-label="Your menu" className="absolute right-0 top-full z-40 mt-2 w-60 rounded-lg border border-line bg-surface p-1 shadow-xl">
          <div className="border-b border-line px-3 py-2">
            <p className="truncate text-sm font-medium">{name}</p>
            <p className="truncate text-xs text-muted">{user.email ?? user.username}</p>
          </div>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            className={cx(ITEM, 'mt-1')}
            onClick={() => {
              setOpen(false)
              void navigate('/profile')
            }}
          >
            Your profile
          </button>
          <div role="group" aria-label="Theme" className="my-1 border-y border-line py-1">
            {THEMES.map((t) => (
              <button
                key={t.value}
                type="button"
                role="menuitemradio"
                aria-checked={prefs.theme === t.value}
                tabIndex={-1}
                className={ITEM}
                onClick={() => update({ theme: t.value })}
              >
                <span aria-hidden className="w-4 text-brand">
                  {prefs.theme === t.value ? '✓' : ''}
                </span>
                {t.label}
              </button>
            ))}
          </div>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            disabled={signOut.isPending}
            className={ITEM}
            onClick={() =>
              signOut.mutate(undefined, {
                onError: (e) => toast.push({ kind: 'error', title: 'Could not sign out', detail: e.message }),
              })
            }
          >
            Sign out
          </button>
        </div>
      )}
    </div>
  )
}
