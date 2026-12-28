import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useConnectivityStore } from '@/stores/connectivity-store'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { DegradedModeBanner } = await import('./DegradedModeBanner')

describe('DegradedModeBanner', () => {
  afterEach(() => {
    act(() => useConnectivityStore.setState({ isConnected: true, isChecking: false }))
  })

  it('says nothing while the server answers or is being checked', () => {
    render(<DegradedModeBanner />)
    expect(screen.queryByText('error.degradedMode')).not.toBeInTheDocument()
    act(() => useConnectivityStore.setState({ isConnected: false, isChecking: true }))
    expect(screen.queryByText('error.degradedMode')).not.toBeInTheDocument()
  })

  it('names what stopped answering', () => {
    useConnectivityStore.setState({ isConnected: false, isChecking: false })
    render(<DegradedModeBanner />)
    expect(screen.getByText('error.degradedMode')).toBeInTheDocument()
    expect(screen.getByText('error.degradedModeHint')).toBeInTheDocument()
  })

  it('closes on request, and comes back fresh at the next outage', () => {
    useConnectivityStore.setState({ isConnected: false, isChecking: false })
    render(<DegradedModeBanner />)
    fireEvent.click(screen.getByRole('button', { name: 'common.close' }))
    expect(screen.queryByText('error.degradedMode')).not.toBeInTheDocument()

    act(() => useConnectivityStore.setState({ isConnected: true }))
    act(() => useConnectivityStore.setState({ isConnected: false }))
    expect(screen.getByText('error.degradedMode')).toBeInTheDocument()
  })
})
