import { useState, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { FormLayout } from '@astryxdesign/core/FormLayout'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { useAccountHistory, useAddSnapshot } from '@/features/accounts/hooks'
import { extractErrorMessage } from '@/lib/errors'
import {
  capitalizeFirst,
  editableAmount,
  localeFromLanguage,
  parseAmount,
  getCachedDateTimeFormat,
} from '@/lib/utils'
import { DialogForm } from '@/components/shared/DialogForm'
import { ErrorState } from '@/components/shared/ErrorState'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import type { BalanceSnapshot } from '@/types/api'

function getLast12Months(locale: string) {
  const months = []
  const now = new Date()
  for (let i = 0; i < 12; i++) {
    const d = new Date(now.getFullYear(), now.getMonth() - i, 1)
    const year = d.getFullYear()
    const month = d.getMonth() + 1
    const key = `${year}-${String(month).padStart(2, '0')}`
    const lastDay = new Date(year, month, 0).getDate()
    const date = `${key}-${String(lastDay).padStart(2, '0')}`
    const label = capitalizeFirst(
      getCachedDateTimeFormat(locale, 'month-year', { month: 'long', year: 'numeric' }).format(d),
      locale,
    )
    months.push({ key, year, month, date, label })
  }
  return months
}

function snapshotForMonth(history: BalanceSnapshot[], year: number, month: number) {
  return history
    .filter((s) => {
      const [y, m] = s.date.split('-').map(Number)
      return y === year && m === month
    })
    .toSorted((a, b) => b.date.localeCompare(a.date))[0]
}

interface MonthEndBalanceModalProps {
  open: boolean
  onClose: () => void
  accountId: number
  /** A card's debt is stored negative; the user reads and types the positive amount owed. */
  amountOwed?: boolean
}

export function MonthEndBalanceModal({
  open,
  onClose,
  accountId,
  amountOwed = false,
}: MonthEndBalanceModalProps) {
  return (
    <Dialog
      isOpen={open}
      onOpenChange={(o) => {
        if (!o) onClose()
      }}
      width={480}
      padding={6}
      purpose="form"
    >
      {/* Mounted while open only: the balances are asked for when the member comes to edit them. */}
      {open && (
        <MonthEndContent
          key={accountId}
          accountId={accountId}
          amountOwed={amountOwed}
          onClose={onClose}
        />
      )}
    </Dialog>
  )
}

/**
 * The form once the recorded balances are there: its inputs seed from them via lazy initializers,
 * and empty ones would save beside a month's balance instead of over it.
 */
function MonthEndContent({
  accountId,
  amountOwed,
  onClose,
}: {
  accountId: number
  amountOwed: boolean
  onClose: () => void
}) {
  const { t } = useTranslation()
  const { data: history, isError, refetch } = useAccountHistory(accountId)

  if (history) {
    return (
      <MonthEndForm
        accountId={accountId}
        history={history}
        amountOwed={amountOwed}
        onClose={onClose}
      />
    )
  }

  return (
    <DialogForm
      title={t('accounts.monthlyHistory')}
      onClose={onClose}
      onSubmit={() => {}}
      submitLabel={t('accounts.addSnapshot')}
      canSubmit={false}
    >
      {isError ? (
        <ErrorState headingLevel={3} message={t('common.error')} onRetry={() => void refetch()} />
      ) : (
        <Skeleton height={320} />
      )}
    </DialogForm>
  )
}

interface MonthEndFormProps {
  accountId: number
  history: BalanceSnapshot[]
  amountOwed: boolean
  onClose: () => void
}

function MonthEndForm({ accountId, history, amountOwed, onClose }: MonthEndFormProps) {
  const { t, i18n } = useTranslation()
  const addSnapshot = useAddSnapshot()

  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const months = useMemo(() => getLast12Months(locale), [locale])
  const [values, setValues] = useState<Record<string, string>>(() => {
    const initial: Record<string, string> = {}
    months.forEach(({ key, year, month }) => {
      const snap = snapshotForMonth(history, year, month)
      if (snap)
        initial[key] = editableAmount(amountOwed ? Math.abs(snap.balance) : snap.balance, locale)
    })
    return initial
  })
  const [modified, setModified] = useState<Set<string>>(new Set())
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const handleChange = (key: string, value: string) => {
    setValues((prev) => ({ ...prev, [key]: value }))
    setModified((prev) => new Set([...prev, key]))
  }

  const handleSave = async () => {
    setSaving(true)
    setError(null)
    const toSave = months.filter(({ key }) => modified.has(key) && values[key] !== '')
    try {
      await Promise.all(
        toSave.map(({ key, year, month, date }) => {
          const existing = snapshotForMonth(history, year, month)
          const saveDate = existing ? existing.date : date
          return addSnapshot.mutateAsync({
            id: accountId,
            balance: parseAmount(values[key]),
            date: saveDate,
          })
        }),
      )
      onClose()
    } catch (err) {
      setError(extractErrorMessage(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <DialogForm
      title={t('accounts.monthlyHistory')}
      subtitle={amountOwed ? t('accounts.currentDebt') : undefined}
      onClose={onClose}
      onSubmit={() => void handleSave()}
      // The count says how many months the save will write.
      submitLabel={
        modified.size > 0
          ? `${t('accounts.addSnapshot')} (${modified.size})`
          : t('accounts.addSnapshot')
      }
      submitting={saving}
      canSubmit={modified.size > 0}
      error={error}
    >
      {/* The month beside its amount from 480 px, the way a statement reads; above it on a phone.
          Every month is optional: only the ones touched are saved. */}
      <FormLayout direction="horizontal-labels" defaultOptionality="optional">
        {months.map(({ key, label }) => (
          <PrivateAmountField
            key={key}
            label={label}
            value={values[key] ?? ''}
            onChange={(value) => handleChange(key, value)}
          />
        ))}
      </FormLayout>
    </DialogForm>
  )
}
