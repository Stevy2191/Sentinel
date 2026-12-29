import { createContext, useContext } from 'react'

/** Runs a request that signs in to a device with somebody's own credential.
 * If they never said that this device may get it, asks them, and runs the
 * request again with the device's key. Asks for a second step where the
 * server wants one. */
export type MeetDevice = <T>(request: (deviceKey?: string) => Promise<T>) => Promise<T>

export const MeetDeviceContext = createContext<MeetDevice | null>(null)

export function useMeetDevice(): MeetDevice {
  const meet = useContext(MeetDeviceContext)
  if (!meet) throw new Error('useMeetDevice must be used inside <MeetDeviceProvider>')
  return meet
}
