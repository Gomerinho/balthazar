import { useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useLoginWithRememberMe } from '@/features/mfa/hooks'
import { safeRedirect, isOAuthAuthorizeRedirect } from '@/lib/utils'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { TextInput } from '@astryxdesign/core/TextInput'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

export function LoginPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [rememberMe, setRememberMe] = useState(false)
  const [showPw, setShowPw] = useState(false)
  // Set by a press of Sign in: an empty field then says so under itself, not before.
  const [submitted, setSubmitted] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const loginMutation = useLoginWithRememberMe()
  const navigate = useNavigate()
  const redirect = safeRedirect(searchParams.get('redirect'))

  // A /oauth2/ target is the backend authorize endpoint (native app login) — hand off with a
  // full-page navigation so the server resumes the flow; everything else is an in-app SPA route.
  const finishLogin = (target: string) => {
    if (isOAuthAuthorizeRedirect(target)) window.location.assign(target)
    else void navigate(target, { replace: true })
  }

  const usernameMissing = username.trim() === ''
  const passwordMissing = password === ''

  const handleSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault()
    setSubmitted(true)
    setError(null)
    if (usernameMissing || passwordMissing || loginMutation.isPending) return
    try {
      const result = await loginMutation.mutateAsync({ username, password, rememberMe })
      if (result.mfaRequired) {
        // Branch off to /login/mfa — the mfa_challenge cookie is now set.
        // Forward both the post-MFA redirect target and the rememberMe flag
        // so the user's preference survives the second hop. (Server-side, the
        // remember_me claim was already encoded into the mfa_challenge JWT —
        // the URL param is purely UI state for the trust-device checkbox.)
        const params = new URLSearchParams()
        if (redirect && redirect !== '/') params.set('redirect', redirect)
        if (rememberMe) params.set('rememberMe', '1')
        const qs = params.toString()
        void navigate(`/login/mfa${qs ? `?${qs}` : ''}`)
        return
      }
      finishLogin(redirect)
    } catch (err: unknown) {
      const status = getErrorStatus(err)
      if (status === undefined) {
        setError(t('auth.networkError'))
      } else if (status === 401) {
        setError(t('auth.error'))
      } else {
        setError(formatApiError(err, t, 'auth.loginGenericError'))
      }
    }
  }

  return (
    <PublicPage>
      <PublicCard title={t('auth.login')} subtitle={t('auth.loginTagline')}>
        <form
          data-testid="login-form"
          noValidate
          onSubmit={handleSubmit}
          className="flex flex-col gap-5"
        >
          <TextInput
            data-testid="login-username"
            label={t('auth.username')}
            value={username}
            onChange={setUsername}
            autoComplete="username"
            hasAutoFocus
            autoCapitalize="none"
            hasSpellCheck={false}
            status={
              submitted && usernameMissing
                ? { type: 'error', message: t('auth.usernameMissing') }
                : undefined
            }
          />
          <div className="flex flex-col gap-2">
            <PasswordField
              data-testid="login-password"
              label={t('auth.password')}
              value={password}
              onChange={setPassword}
              revealed={showPw}
              error={submitted && passwordMissing ? t('auth.passwordMissing') : undefined}
            />
            <FieldToggle
              label={showPw ? t('auth.hidePassword') : t('auth.showPassword')}
              onClick={() => setShowPw((v) => !v)}
            />
          </div>
          <CheckboxInput
            label={t('auth.rememberMe')}
            description={t('auth.rememberMeDesc')}
            value={rememberMe}
            onChange={setRememberMe}
          />

          {error && <Banner data-testid="login-error" role="alert" status="error" title={error} />}

          <Button
            data-testid="login-submit"
            type="submit"
            label={t('auth.loginButton')}
            variant="primary"
            isLoading={loginMutation.isPending}
            className="w-full"
          />
        </form>
      </PublicCard>
    </PublicPage>
  )
}
