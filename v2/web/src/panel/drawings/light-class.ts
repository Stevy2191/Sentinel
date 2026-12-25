import type { Blink, Light } from '../lights'

export const lightClass = (light: Light, blink: Blink = '') => `${light === 'off' ? '' : `rf-l-${light}`}${blink ? ` rf-fl-${blink}` : ''}`
