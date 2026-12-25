import { useNavigate } from 'react-router'

/** Opens a page in TV mode. */
export function useTv() {
  const navigate = useNavigate()
  return (path: string) => {
    // Not every browser can; TV mode works in a window too.
    void document.documentElement.requestFullscreen?.().catch(() => undefined)
    void navigate(path)
  }
}
