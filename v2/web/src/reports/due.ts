const DAY = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' })

/** "Jan 29, 2027". A day has no time zone. */
export const dayText = (day: string) => DAY.format(new Date(`${day}T00:00:00Z`))
export const dueText = (day: string) => `due ${dayText(day)}`
