import '@testing-library/jest-dom/vitest'
import { act, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (key) => m.get(key) ?? null,
    setItem: (key, value) => void m.set(key, String(value)),
    removeItem: (key) => void m.delete(key),
    clear: () => m.clear(),
    key: (index) => [...m.keys()][index] ?? null,
    get length() { return m.size },
  } as Storage
}

vi.stubGlobal('localStorage', memoryStorage())
vi.stubGlobal('sessionStorage', memoryStorage())

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { ConnectionGuard } = await import('./ConnectionGuard')
const { useAppStore } = await import('@/stores/app-store')
const { useConnectivityStore } = await import('@/stores/connectivity-store')

describe('ConnectionGuard', () => {
  const originalFetch = globalThis.fetch

  beforeEach(() => {
    useAppStore.setState({ demoMode: false })
    useConnectivityStore.setState({ isConnected: true, isChecking: false })
  })

  afterEach(() => {
    globalThis.fetch = originalFetch
    vi.restoreAllMocks()
  })

  it('says it is connecting, then that the server cannot be reached', async () => {
    let rejectHealth!: (reason?: unknown) => void
    globalThis.fetch = vi.fn(
      () => new Promise<Response>((_, reject) => {
        rejectHealth = reject
      }),
    )

    render(
      <ConnectionGuard>
        <div>app-content</div>
      </ConnectionGuard>,
    )

    expect(screen.getByText('error.connecting')).toBeInTheDocument()

    await act(async () => {
      rejectHealth(new Error('network'))
    })

    expect(await screen.findByText('error.noConnectionDesc')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'error.noConnection' })).toBeInTheDocument()
  })

  it('renders children once the health probe succeeds', async () => {
    globalThis.fetch = vi.fn().mockResolvedValue(new Response(null, { status: 200 }))

    render(
      <ConnectionGuard>
        <div>app-content</div>
      </ConnectionGuard>,
    )

    await waitFor(() => {
      expect(screen.getByText('app-content')).toBeInTheDocument()
    })
  })
})
