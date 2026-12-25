/** Round steps for a y axis from 0 (or below) to at least `high`; `fit`
 * starts near `low` instead. */
export function yTicks(low: number, high: number, count = 4, fit = false): number[] {
  const from = fit && high > low ? low : Math.min(0, low)
  if (high === from) return [from, from + 1]
  const span = high - from
  const rough = span / count
  const power = 10 ** Math.floor(Math.log10(rough))
  const step = power * ([1, 2, 5, 10].find((m) => m * power >= rough) ?? 10)
  const ticks: number[] = []
  for (let i = Math.floor(from / step); ; i++) {
    // No 0.30000000000000004.
    const v = Number((i * step).toPrecision(12))
    ticks.push(v)
    if (v >= high) return ticks
  }
}

/** Evenly spread moments between two, both ends included. */
export function xTicks(from: number, to: number, count: number): number[] {
  return Array.from({ length: count }, (_, i) => Math.round(from + ((to - from) * i) / (count - 1)))
}
