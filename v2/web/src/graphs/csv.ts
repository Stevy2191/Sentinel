/** A cell of a table for a spreadsheet. What starts like a formula stays text. */
export const csvCell = (s: string) => `"${(/^[=+\-@\t\r]/.test(s) ? `'${s}` : s).replaceAll('"', '""')}"`

export const csvTable = (rows: string[][]) => rows.map((r) => r.map(csvCell).join(',') + '\r\n').join('')
