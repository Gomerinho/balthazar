import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, type InitialEntry } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined })

const { AdminPage } = await import('./AdminPage')

function Landing() {
  const location = useLocation()
  return <p data-testid="landing">{`${location.pathname}${location.search} from ${(location.state as { from?: string } | null)?.from ?? '-'}`}</p>
}

function renderAt(entry: InitialEntry) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/admin" element={<AdminPage />} />
        <Route path="/settings" element={<Landing />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('AdminPage, now an address of Settings', () => {
  beforeEach(() => {
  })

  it('sends each former tab to the Settings section it became', () => {
    renderAt('/admin?tab=system')
    expect(screen.getByTestId('landing')).toHaveTextContent('/settings?tab=diagnostics from -')
  })

  it('opens Members and access when the address names no tab', () => {
    renderAt('/admin')
    expect(screen.getByTestId('landing')).toHaveTextContent('/settings?tab=members')
  })

  it('keeps where Back returns to, from the page that linked here', () => {
    renderAt({ pathname: '/admin', search: '?tab=ai', state: { from: '/budget/categorize' } })
    expect(screen.getByTestId('landing')).toHaveTextContent('/settings?tab=ai from /budget/categorize')
  })
})
