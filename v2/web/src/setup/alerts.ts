import { api } from '../api/client'
import type { Action } from '../alerts/actions'
import { inputOf } from '../alerts/actions'
import { CHANNEL_KINDS, channelDraft, channelInput, type ChannelDetail } from '../alerts/channels'
import type { Media } from '../alerts/media'

/** Ways that setup offers; the others wait in Integrations. */
export const WAYS = ['email', 'ntfy', 'teams', 'webex'].map((kind) => ({ kind, label: CHANNEL_KINDS[kind]?.label ?? kind }))

/** What a first try made, so that a second one changes it. */
export interface Made {
  channel?: number
  media?: number
}

/** Makes a channel, has it reach this person (or, for a Teams channel,
 * everyone there), and sends a test. Returns the message's id. */
export async function connect(kind: string, values: Record<string, string>, address: string, made: Made): Promise<number> {
  const input = channelInput({ ...channelDraft(kind), values })
  const channel = await (made.channel === undefined ? api<ChannelDetail>('POST', '/alert-channels', input) : api<ChannelDetail>('PUT', `/alert-channels/${made.channel}`, input))
  made.channel = channel.id
  if (!CHANNEL_KINDS[kind]?.person) {
    await tellToo(channel.id)
    return (await api<{ id: number }>('POST', `/alert-channels/${channel.id}/test`, {})).id
  }
  const mine = { channel_id: channel.id, address, min_severity: 'warning', time_period_id: null, enabled: true }
  const media = await (made.media === undefined ? api<Media>('POST', '/media', mine) : api<Media>('PUT', `/media/${made.media}`, mine))
  made.media = media.id
  return (await api<{ id: number }>('POST', `/media/${media.id}/test`)).id
}

/** Adds a channel to those that the standard action tells first. */
async function tellToo(id: number) {
  const action = (await api<Action[]>('GET', '/alert-actions')).find((a) => a.built_in)
  const [first, ...rest] = action?.steps ?? []
  if (!action || !first || first.kind !== 'send' || first.to.some((r) => r.kind === 'channel' && r.id === id)) return
  await api('PUT', `/alert-actions/${action.id}`, { ...inputOf(action), steps: [{ ...first, to: [...first.to, { kind: 'channel', id }] }, ...rest] })
}
