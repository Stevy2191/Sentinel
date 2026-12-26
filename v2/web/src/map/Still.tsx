import { useRef } from 'react'
import type { MapView, NetworkMap } from './map'
import { Picture } from './Picture'
import { useFitted } from './use-zoom'

const nothing = () => undefined

interface StillProps {
  map: NetworkMap
  view: MapView
  moving?: boolean
  /** How much larger than drawn it may get. */
  most?: number
}

/** All of a map, only to look at. What is around it says the same in words. */
export function Still({ map, view, moving, most }: StillProps) {
  const box = useRef<HTMLDivElement>(null)
  const camera = useFitted(box, map.drawing.width, map.drawing.height, most)
  return (
    <div {...{ inert: '' }} className="h-full w-full">
      <Picture map={map} view={view} moving={moving} camera={camera} box={box} dragging={false} chosen={null} found={null} onChoose={nothing} onSite={nothing} />
    </div>
  )
}
