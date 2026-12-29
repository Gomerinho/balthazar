import type { QueryClient } from '@tanstack/react-query'

/**
 * Wipes the cached answers, so nothing of a previous session leaks across the auth boundary: the
 * query keys are not scoped by user (`['dashboard', range]`, `['accounts']`, …) and the data stays
 * fresh for a minute.
 *
 * Call it on EVERY auth-boundary crossing: logout, and the exact moment a login establishes a real
 * session (the non-MFA branch of the password step, and MFA verification). It is deliberately NOT
 * called on the `mfaRequired` branch: no session exists yet there, and the server severs any
 * lingering session cookies at that point instead (see {@code AuthCookieWriter#clearSessionCookies}).
 */
export function resetClientState(queryClient: QueryClient) {
  queryClient.clear()
}
