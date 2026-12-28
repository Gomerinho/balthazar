import '@testing-library/jest-dom/vitest'
import { readdirSync } from 'node:fs'
import { join } from 'node:path'
import { describe, it, expect } from 'vitest'
import { fireEvent, render } from '@testing-library/react'
import fr from '@/i18n/locales/fr.json'
import { CountryFlag } from './CountryFlag'

const flag = (code: string | null) => {
  const { container } = render(<CountryFlag code={code} />)
  return { img: container.querySelector('img'), fallback: () => container.querySelector('[data-slot="country-flag-fallback"]') }
}

describe('CountryFlag', () => {
  it('draws the bundled flag, silent for a screen reader', () => {
    const { img } = flag('JP')
    expect(img).toHaveAttribute('src', '/flags/jp.svg')
    expect(img).toHaveAttribute('alt', '')
  })

  it.each(['XU', 'other', 'Etats-Unis', null])('draws a neutral mark for %s, which has no flag', (code) => {
    const { img, fallback } = flag(code)
    expect(img).toBeNull()
    expect(fallback()).toBeInTheDocument()
  })

  it('falls back to the neutral mark when the flag does not load', () => {
    const { img, fallback } = flag('ZZ')
    fireEvent.error(img!)
    expect(fallback()).toBeInTheDocument()
  })

  it('bundles a flag for every country the locales name', () => {
    const bundled = new Set(readdirSync(join(process.cwd(), 'public/flags')))
    const codes = Object.keys(fr.holdings.insight.countryNames).filter((code) => code !== 'XU' && code !== 'other')
    expect(codes.filter((code) => !bundled.has(`${code.toLowerCase()}.svg`))).toEqual([])
  })
})
