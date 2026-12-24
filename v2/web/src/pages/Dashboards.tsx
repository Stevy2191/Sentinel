import { useNavigate } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { Board } from '../surveillance/Board'
import { Button } from '../ui'

/** Sentinel's own dashboard. TV mode shows it on the whole screen. */
export function Dashboards() {
  const navigate = useNavigate()
  const tv = () => {
    // Not every browser can; TV mode works in a window too.
    void document.documentElement.requestFullscreen?.().catch(() => undefined)
    void navigate('/tv')
  }
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Surveillance"
        actions={
          <Button variant="primary" onClick={tv}>
            TV mode
          </Button>
        }
      />
      <Board />
    </div>
  )
}
