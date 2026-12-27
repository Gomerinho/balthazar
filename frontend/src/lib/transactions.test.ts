import { describe, expect, it } from 'vitest'
import type { Transaction } from '@/types/api'
import { transactionDescription } from './transactions'

const row = (over: Partial<Transaction>) =>
  ({ isManual: true, ticker: 'ETH', name: null, txType: 'BUY', type: null, description: 'stored', ...over }) as Transaction

describe('transactionDescription', () => {
  it('keeps the wording of a staking reward, which is stored as a purchase', () => {
    expect(transactionDescription(row({ type: 'STAKING_REWARD' }), key => key)).toBe('stored')
    expect(transactionDescription(row({}), key => key)).toBe('accounts.buy ETH')
  })
})
