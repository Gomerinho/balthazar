import { useState } from 'react'
import { useParams, useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Link } from '@astryxdesign/core/Link'
import { authApi } from '@/features/auth/api'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

const MIN_PASSWORD_LENGTH = 8

/**
 * Where the link of the administrator recovery leads (docs/features/admin-recovery.md): choose a new
 * password.
 */
export function ActivationPage() {
  const { t } = useTranslation()
  const { token } = useParams<{ token: string }>()
  const navigate = useNavigate()
  const [password, setPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [showPasswords, setShowPasswords] = useState(false)
  // Set by a press of the button: the password fields then say what is wrong under themselves.
  const [submitted, setSubmitted] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [success, setSuccess] = useState(false)

  const tooShort = password.length < MIN_PASSWORD_LENGTH
  const mismatch = password !== confirmPassword

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    setSubmitted(true)
    if (tooShort || mismatch) {
      // The focus goes to the first field that says what is wrong, once it has rendered.
      const form = e.currentTarget as HTMLFormElement
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    if (loading) return
    if (!token) {
      setError(t('activation.errors.invalidLink'))
      return
    }

    setLoading(true)
    try {
      await authApi.activate(token, password)
      setSuccess(true)
      setTimeout(() => navigate('/login'), 2000)
    } catch (err: unknown) {
      // An unknown token answers 401 and an expired one 400: a dead link, not an expired session.
      const status = getErrorStatus(err)
      setError(
        status === 400 || status === 401
          ? t('activation.errors.failed')
          : formatApiError(err, t, 'activation.errors.failed'),
      )
    } finally {
      setLoading(false)
    }
  }

  if (success) {
    return (
      <PublicPage>
        <PublicCard title={t('activation.successTitle')} subtitle={t('activation.successRedirect')}>
          <span className="self-center">
            <Link href="/login" isStandalone>
              {t('activation.successLink')}
            </Link>
          </span>
        </PublicCard>
      </PublicPage>
    )
  }

  return (
    <PublicPage width={440}>
      <PublicCard title={t('activation.title')} subtitle={t('activation.subtitle')}>
        <form noValidate onSubmit={handleSubmit} className="flex flex-col gap-5">
          <PasswordField
            label={t('activation.password')}
            description={t('activation.passwordHint')}
            value={password}
            onChange={setPassword}
            autoComplete="new-password"
            revealed={showPasswords}
            error={submitted && tooShort ? t('activation.errors.passwordTooShort') : undefined}
          />
          <div className="flex flex-col gap-2">
            <PasswordField
              label={t('activation.confirmPassword')}
              value={confirmPassword}
              onChange={setConfirmPassword}
              autoComplete="new-password"
              revealed={showPasswords}
              error={
                submitted && !tooShort && mismatch
                  ? t('activation.errors.passwordMismatch')
                  : undefined
              }
            />
            <FieldToggle
              label={showPasswords ? t('activation.hidePasswords') : t('activation.showPasswords')}
              onClick={() => setShowPasswords((v) => !v)}
            />
          </div>

          {error && <Banner role="alert" status="error" title={error} />}

          <Button
            type="submit"
            label={t('activation.submit')}
            variant="primary"
            isLoading={loading}
            className="w-full"
          />
        </form>
      </PublicCard>
    </PublicPage>
  )
}
