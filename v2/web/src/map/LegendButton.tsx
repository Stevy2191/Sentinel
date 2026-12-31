import type { ComponentProps } from 'react'
import { Popover } from '../ui'
import { Legend } from './Legend'

/** What the lines and boxes say, for when somebody wants to know. */
export function LegendButton(props: ComponentProps<typeof Legend>) {
  return (
    <Popover label="Legend" title="Legend" size="sm">
      {() => <Legend {...props} />}
    </Popover>
  )
}
