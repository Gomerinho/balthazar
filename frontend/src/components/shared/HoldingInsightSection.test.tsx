import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { render, screen, fireEvent, within } from '@testing-library/react'
import { HoldingInsightSection } from './HoldingInsightSection'
import { formatPercent } from '@/lib/utils'
import type { SecurityInsight } from '@/types/api'

const useSecurityInsight = vi.fn()

vi.mock('@/features/accounts/hooks', () => ({
  useSecurityInsight: (...args: unknown[]) => useSecurityInsight(...args),
}))

// Minimal i18n stub: translate the namespaced keys this component looks up,
// otherwise fall back to the provided default string (mirrors t(key, raw)).
// The second arg is only a fallback when it is a string — t(key, {opts}) returns the key and its values.
const TEST_LABELS: Record<string, string> = {
  'holdings.insight.countryNames.US': 'United States',
  'holdings.insight.countryNames.JP': 'Japan',
  'holdings.insight.sectorNames.technology': 'Technology',
  'holdings.insight.sectorNames.financial_services': 'Financial Services',
}
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, arg?: unknown) =>
      TEST_LABELS[key]
      ?? (typeof arg === 'string' ? arg : arg ? `${key}:${Object.values(arg).join('|')}` : key),
  }),
}))

function mockInsight(data: SecurityInsight | Record<string, never> | undefined, isLoading = false) {
  useSecurityInsight.mockReturnValue({ data, isLoading })
}

const etfComposition: SecurityInsight = {
  ticker: 'IWDA',
  assetType: 'ETF',
  composition: {
    companies: [{ label: 'Apple', percent: 5.1 }, { label: 'Microsoft', percent: 4.4 }],
    countries: [{ label: 'US', percent: 70.8 }, { label: 'JP', percent: 6.0 }],
    sectors: [{ label: 'technology', percent: 24.1 }, { label: 'financial_services', percent: 16.4 }],
    source: 'iShares',
    asOf: '2026-05-31',
  },
}

describe('HoldingInsightSection', () => {
  const list = (axis: string) => screen.getByRole('list', { name: new RegExp(`holdings.insight.${axis}`) })
  const rowTexts = (axis: string) => within(list(axis)).getAllByRole('listitem').map((row) => row.textContent)
  const fill = (label: string) =>
    screen.getByText(label).closest('li')!.querySelector<HTMLElement>('[data-slot="slice-fill"]')

  const wideFund = (sectors = [{ label: 'technology', percent: 60 }]): SecurityInsight => ({
    ticker: 'WIDE',
    assetType: 'ETF',
    composition: {
      // Out of order on purpose: the list sorts.
      companies: [
        { label: 'C', percent: 10 }, { label: 'A', percent: 20 }, { label: 'B', percent: 15 },
        { label: 'D', percent: 5 }, { label: 'E', percent: 4 }, { label: 'F', percent: 3 },
      ],
      countries: [{ label: 'US', percent: 70 }, { label: 'other', percent: 30 }],
      sectors,
      source: null,
      asOf: null,
    },
  })

  it('lists companies, countries and sectors, each row with its name, share and bar', () => {
    mockInsight(etfComposition)
    render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)

    expect(rowTexts('companies')[0]).toBe(`Apple${formatPercent(5.1)}`)
    expect(rowTexts('countries')[0]).toBe(`United States${formatPercent(70.8)}`)
    expect(rowTexts('sectors')[0]).toBe(`Technology${formatPercent(24.1)}`)
    expect(fill('United States')?.style.width).toBe('70.8%')
    expect(screen.queryByRole('radio')).not.toBeInTheDocument()
  })

  it('puts a flag before each country, and none before a company or a sector', () => {
    mockInsight(wideFund())
    render(<HoldingInsightSection ticker="WIDE" name="Wide" open />)
    expect(list('countries').querySelector('img')).toHaveAttribute('src', '/flags/us.svg')
    expect(list('countries').querySelectorAll('[data-slot="country-flag-fallback"]')).toHaveLength(1)
    expect(list('companies').querySelector('img')).toBeNull()
    expect(list('sectors').querySelector('img')).toBeNull()
  })

  it('shows the five largest first, then every row with the remainder last and grey', () => {
    mockInsight(wideFund())
    render(<HoldingInsightSection ticker="WIDE" name="Wide" open />)
    const names = () => rowTexts('companies').map((text) => text!.replace(/\d.*$/, ''))

    expect(names()).toEqual(['A', 'B', 'C', 'D', 'E'])
    fireEvent.click(screen.getByRole('button', { name: 'holdings.insight.showAll:7' }))
    expect(names().slice(0, 6)).toEqual(['A', 'B', 'C', 'D', 'E', 'F'])
    expect(rowTexts('companies')[6]).toBe(`holdings.insight.outsideTop:6${formatPercent(43)}`)
    expect(fill('holdings.insight.outsideTop:6')).toHaveClass('bg-muted-foreground')
    expect(fill('A')).not.toHaveClass('bg-muted-foreground')

    fireEvent.click(screen.getByRole('button', { name: 'holdings.insight.showLess' }))
    expect(names()).toHaveLength(5)
  })

  it('gives the weight of the top three companies, unless they are the whole list', () => {
    mockInsight(wideFund())
    const { unmount } = render(<HoldingInsightSection ticker="WIDE" name="Wide" open />)
    expect(screen.getByText(`holdings.insight.topThree:${formatPercent(45)}`)).toBeInTheDocument()
    unmount()

    mockInsight(etfComposition)
    render(<HoldingInsightSection ticker="IWDA" name="World" open />)
    expect(screen.queryByText(/topThree/)).not.toBeInTheDocument()
  })

  it('says in a sentence that a fund has one sector above 95%, and lists the sectors at 95%', () => {
    mockInsight(wideFund([{ label: 'technology', percent: 95.1 }]))
    const { unmount } = render(<HoldingInsightSection ticker="WIDE" name="Wide" open />)
    expect(screen.getByText(`holdings.insight.singleSector:Technology|${formatPercent(95.1)}`)).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: /holdings.insight.sectors/ })).not.toBeInTheDocument()
    unmount()

    mockInsight(wideFund([{ label: 'technology', percent: 95 }]))
    render(<HoldingInsightSection ticker="WIDE" name="Wide" open />)
    expect(rowTexts('sectors')).toHaveLength(2)
  })

  it("names the followed instrument when the composition is its own", () => {
    mockInsight({ ...etfComposition, followed: 'IE00B4L5Y983' })
    render(<HoldingInsightSection ticker="LINE" name="Line" open line={{ accountId: 1, ticker: 'LINE' }} />)
    expect(screen.getByText('holdings.insight.followed:IE00B4L5Y983')).toBeInTheDocument()
    expect(useSecurityInsight).toHaveBeenLastCalledWith('LINE', 'Line', true, { accountId: 1, ticker: 'LINE' })
  })

  it('names the followed instrument even when it has no composition', () => {
    mockInsight({ ticker: 'LINE', assetType: 'ETF', composition: null, followed: 'IE00B4L5Y983' })
    render(<HoldingInsightSection ticker="LINE" name="Line" open />)
    expect(screen.getByText('holdings.insight.followed:IE00B4L5Y983')).toBeInTheDocument()
  })

  it('adds an "others" remainder row when slices sum below 100%', () => {
    mockInsight(etfComposition)
    render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)
    // countries sum to 76.8% → an "Autres" remainder is expected.
    expect(screen.getAllByText('holdings.insight.others').length).toBeGreaterThan(0)
  })

  it('clamps out-of-range percentages and omits fill bars for non-positive slices and tiny remainders', () => {
    mockInsight({
      ticker: 'EDGE',
      assetType: 'ETF',
      composition: {
        companies: [
          { label: 'Overweight', percent: 120 },
          { label: 'ZeroSlice', percent: 0 },
        ],
        countries: [{ label: 'US', percent: 99.6 }],
        sectors: [],
        source: null,
        asOf: null,
      },
    })
    render(<HoldingInsightSection ticker="EDGE" name="Edge ETF" open />)

    expect(fill('Overweight')?.style.width).toBe('100%')
    expect(fill('ZeroSlice')).toBeNull()

    // 99.6% leaves 0.4% (<= 0.5%) so no "Others" row should be added.
    expect(screen.queryByText('holdings.insight.others')).not.toBeInTheDocument()
  })

  it("shows nothing for a share, whose kind is one of the position's facts", () => {
    mockInsight({ ticker: 'AAPL', assetType: 'STOCK', composition: null })
    const { container } = render(<HoldingInsightSection ticker="AAPL" name="Apple Inc." open />)
    expect(container).toBeEmptyDOMElement()
  })

  it('shows an unavailable note for an ETF without composition', () => {
    mockInsight({ ticker: 'XYZ', assetType: 'ETF', composition: null })
    render(<HoldingInsightSection ticker="XYZ" name="Some ETF" open />)
    expect(screen.getByText('holdings.insight.unavailable')).toBeInTheDocument()
  })

  it('renders nothing when the response is empty (unknown ticker / demo fallback)', () => {
    mockInsight({})
    const { container } = render(<HoldingInsightSection ticker="ZZZ" name="Mystery" open />)
    expect(container).toBeEmptyDOMElement()
  })

  it('shows nothing while it loads: most lines are shares, and a placeholder would only make the panel jump', () => {
    mockInsight(undefined, true)
    const { container } = render(<HoldingInsightSection ticker="IWDA" name="iShares Core MSCI World" open />)
    expect(container).toBeEmptyDOMElement()
  })
})
