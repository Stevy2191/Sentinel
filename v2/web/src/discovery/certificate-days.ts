/** Whole days until it ends; negative once it has. */
export const daysLeft = (end: number, now: number) => Math.floor((end - now) / 86_400)

export function daysText(days: number): string {
  if (days < 0) {
    const ago = -days - 1
    if (ago < 2) return ago === 0 ? 'Ended today' : 'Ended yesterday'
    return `Ended ${ago.toLocaleString('en-US')} days ago`
  }
  if (days === 0) return 'In less than a day'
  return days === 1 ? 'In 1 day' : `In ${days.toLocaleString('en-US')} days`
}
