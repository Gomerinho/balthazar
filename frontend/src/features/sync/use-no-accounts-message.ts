import { useAuthStore } from '@/stores/auth-store'

export type NoAccountsMessageKey = 'sync.banks.noAccountsError' | 'sync.banks.noAccountsShort'

/**
 * What to say when a bank authorised the connection but shared no account.
 *
 * The usual cause is Enable Banking's restricted mode, which only the administrator who set it up
 * can act on: they get the full explanation (Control Panel, restricted mode). Everyone else reads
 * the one thing they can do themselves: reconnect and tick the accounts on the bank's screen.
 */
export function useNoAccountsMessageKey(): NoAccountsMessageKey {
  const isAdmin = useAuthStore((s) => s.user?.role) === 'ADMIN'
  return isAdmin ? 'sync.banks.noAccountsError' : 'sync.banks.noAccountsShort'
}
