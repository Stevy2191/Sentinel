import { TvFrame } from '../app/TvFrame'
import { Board } from '../surveillance/Board'

/** Surveillance on a wall. */
export function Tv() {
  return (
    <TvFrame title="Surveillance" back="/dashboards">
      <Board wall />
    </TvFrame>
  )
}
