/** Page numbers to offer, from 1: the first, the last and those around the
 * current one. 0 is a gap. */
export function pageNumbers(page: number, pages: number): number[] {
  const near = (n: number) => n === 1 || n === pages || Math.abs(n - page) <= 1
  const out: number[] = []
  for (let n = 1; n <= pages; n++) {
    if (near(n)) out.push(n)
    // A gap of one page would take as much room as its number.
    else if (near(n - 1)) out.push(near(n + 1) ? n : 0)
  }
  return out
}
