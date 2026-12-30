import { omit } from '@/lib/omit'
import { create } from 'zustand'
import { persist } from 'zustand/middleware'

export type DateFormat = 'locale' | 'iso'

/** What the member keeps of the Christmas mode: everything, the decor without the falling snow, or nothing. */
type ChristmasMode = 'snowing' | 'still' | 'off'

interface AppState {
  sidebarCollapsed: boolean
  /** ISO 4217 code every converted total is expressed in, from `GET /api/setup/status`. Runtime only. */
  referenceCurrency: string
  dateFormat: DateFormat
  dismissedInstanceStatusFingerprint: string | null
  /**
   * Privacy mode: every amount on screen is replaced by a fixed-length mask, chart scales
   * included, so Picsou can be demoed without disclosing what it is worth.
   */
  hideAmounts: boolean
  /** Local custom profile photos keyed by memberId (or "self"), stored as compact 192px data URLs. */
  profilePhotos: Record<string, string>
  /** The Christmas decor, on by default. No date takes it down: a release will. */
  christmasMode: ChristmasMode
  toggleSidebar: () => void
  setReferenceCurrency: (currency: string) => void
  setDateFormat: (format: DateFormat) => void
  setDismissedInstanceStatusFingerprint: (fingerprint: string | null) => void
  toggleHideAmounts: () => void
  setHideAmounts: (hidden: boolean) => void
  setProfilePhoto: (key: string, dataUrl: string | null) => void
  setChristmasMode: (mode: ChristmasMode) => void
}

export const useAppStore = create<AppState>()(
  persist(
    (set) => ({
      sidebarCollapsed: false,
      referenceCurrency: 'EUR',
      dateFormat: 'locale',
      dismissedInstanceStatusFingerprint: null,
      hideAmounts: false,
      profilePhotos: {},
      christmasMode: 'snowing',
      toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
      setReferenceCurrency: (referenceCurrency) => set({ referenceCurrency }),
      setDateFormat: (format) => set({ dateFormat: format }),
      setDismissedInstanceStatusFingerprint: (fingerprint) =>
        set({ dismissedInstanceStatusFingerprint: fingerprint }),
      toggleHideAmounts: () => set((s) => ({ hideAmounts: !s.hideAmounts })),
      setHideAmounts: (hidden) => set({ hideAmounts: hidden }),
      setProfilePhoto: (key, dataUrl) =>
        set((s) => ({
          profilePhotos: dataUrl
            ? { ...s.profilePhotos, [key]: dataUrl }
            : omit(s.profilePhotos, [key]),
        })),
      setChristmasMode: (christmasMode) => set({ christmasMode }),
    }),
    {
      name: 'picsou-app',
      partialize: (s) => ({
        sidebarCollapsed: s.sidebarCollapsed,
        dateFormat: s.dateFormat,
        dismissedInstanceStatusFingerprint: s.dismissedInstanceStatusFingerprint,
        // An allowlist: a field left out here is silently not persisted -- no type error, no
        // runtime error, the setting simply does not survive a reload. Mid-demo, that would be
        // a refresh away from showing everything.
        hideAmounts: s.hideAmounts,
        profilePhotos: s.profilePhotos,
        christmasMode: s.christmasMode,
      }),
    },
  ),
)
