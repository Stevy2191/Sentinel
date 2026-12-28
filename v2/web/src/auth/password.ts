/** Shortest password the server accepts (accounts/password.rs). */
export const MIN_PASSWORD = 14

export const longEnough = (password: string) => [...password].length >= MIN_PASSWORD
