import { create } from 'zustand'
import type { Account } from '@/types/api'

interface SyncDialogState {
  isOpen: boolean
  /** The account whose connection syncs as the dialog opens; none opens the plain list. */
  account: Account | null
  /** A sync started in the dialog is still running, whether or not it is open. */
  isSyncing: boolean
  open: (account?: Account) => void
  close: () => void
  setSyncing: (isSyncing: boolean) => void
}

/** The one sync dialog, in the app frame: any page opens it, and leaving the page keeps its sync. */
export const useSyncDialogStore = create<SyncDialogState>((set) => ({
  isOpen: false,
  account: null,
  isSyncing: false,
  open: (account) => set({ isOpen: true, account: account ?? null }),
  close: () => set({ isOpen: false, account: null }),
  setSyncing: (isSyncing) => set({ isSyncing }),
}))
