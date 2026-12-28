import { Chip } from '../ui/Chip'
import { channelState } from './channels'
import type { Channel } from './media'

export function ChannelChip({ channel }: { channel: Channel }) {
  const { kind, icon, word } = channelState(channel)
  return (
    <Chip kind={kind}>
      <span aria-hidden>{icon}</span> {word}
    </Chip>
  )
}
