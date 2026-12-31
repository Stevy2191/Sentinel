import { Button, cx } from '../ui'

/** Turns the moving dots on the lines on and off. */
export function TrafficButton({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  return (
    <Button size="sm" aria-pressed={on} title="Dots move on the lines, as much as there is traffic" className={cx(on && '!border-brand !bg-brand/15 !text-brand')} onClick={() => onChange(!on)}>
      Show traffic
    </Button>
  )
}
