import { Navigate, useLocation, useSearchParams } from 'react-router'
import { adminRedirectTarget } from '@/pages/settings/settings-sections'

/**
 * The former Administration page, kept as an address: its tabs became sections of Settings, and
 * `/admin?tab=ai` opens the AI one.
 */
export function AdminPage() {
  const [params] = useSearchParams()
  const location = useLocation()
  // The state carries where Back returns to, from a page that linked here.
  return <Navigate to={adminRedirectTarget(params)} state={location.state as unknown} replace />
}
