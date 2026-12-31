import { Button } from '../ui'

/** Closer, further, and all of it again. */
export function ZoomButtons({ onZoom, onFit }: { onZoom: (by: number) => void; onFit: () => void }) {
  return (
    <>
      <Button size="sm" aria-label="Zoom out" onClick={() => onZoom(1 / 1.3)}>
        −
      </Button>
      <Button size="sm" aria-label="Zoom in" onClick={() => onZoom(1.3)}>
        +
      </Button>
      <Button size="sm" title="Shows all of it again" onClick={onFit}>
        Fit
      </Button>
    </>
  )
}
