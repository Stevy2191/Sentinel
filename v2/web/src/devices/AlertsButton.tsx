import { Button, cx } from '../ui'
import { isWatched, type Watchable, type useWatch } from './watching'

interface AlertsButtonProps {
  item: Watchable
  instance: string
  watch: ReturnType<typeof useWatch>
  mayEdit: boolean
}

/** Whether somebody is told, and a click to change that. */
export function AlertsButton({ item, instance, watch, mayEdit }: AlertsButtonProps) {
  const on = isWatched(item)
  const word = on ? 'On' : item.service_state === 'paused' ? 'Paused' : 'Off'
  if (!mayEdit) return <span className={cx(!on && 'text-muted')}>{word}</span>
  return (
    <Button size="sm" variant={on ? 'secondary' : 'ghost'} aria-pressed={on} aria-label={`Alerts for ${instance}`} title={on ? 'Turn off' : 'Turn on'} disabled={watch.isPending} onClick={() => watch.mutate({ items: [{ ...item, instance }], on: !on })}>
      {word}
    </Button>
  )
}
