import { PageHeader } from '../app/PageHeader'
import { useTv } from '../app/use-tv'
import { Board } from '../surveillance/Board'
import { Button } from '../ui'

/** Sentinel's own dashboard. TV mode shows it on the whole screen. */
export function Dashboards() {
  const tv = useTv()
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Surveillance"
        actions={
          <Button variant="primary" onClick={() => tv('/tv')}>
            TV mode
          </Button>
        }
      />
      <Board />
    </div>
  )
}
