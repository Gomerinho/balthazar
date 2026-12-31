import {
  type AnchorHTMLAttributes,
  type FocusEvent,
  type MouseEvent,
  type Ref,
  type TouchEvent,
  useLayoutEffect,
  useRef,
} from 'react'
import { Link, useLocation } from 'react-router'
import { prefetchRoute } from '@/app/route-prefetch'
import { buildBackState } from '@/lib/back-navigation'

type RouterLinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { ref?: Ref<HTMLAnchorElement> }

/** An address inside the app: one path, not another site (`//host`) or a scheme. */
function isAppPath(href: string | undefined): href is string {
  return href != null && href.startsWith('/') && !href.startsWith('//')
}

/**
 * Every Astryx link renders through this component (`LinkProvider` in AppLayout). An app path
 * goes through React Router, so a menu row changes page without reloading the app, and hovering,
 * focusing or touching it starts loading that page's code, as the menu's NavLinks did. Any other
 * address (another site, `mailto:`, an in-page `#anchor`) stays a plain anchor.
 *
 * An app link also carries where it was followed from (`buildBackState`), as the app's own
 * router links into a detail page do: that page's Back control then returns there, to the home
 * page for a goal opened from it, instead of to the page's fixed parent.
 */
export function RouterLink({
  href,
  onMouseEnter,
  onFocus,
  onTouchStart,
  ref,
  ...rest
}: RouterLinkProps) {
  const location = useLocation()
  const inApp = isAppPath(href)
  // React Router's Link merges refs and drops the cleanup a ref callback returns (8.5.5), so
  // Astryx's touch hit area kept a window listener, and with it the whole screen, for every link
  // that had left it. Link gets a ref object instead, and the caller's ref is attached here.
  const anchor = useRef<HTMLAnchorElement>(null)
  useLayoutEffect(() => {
    if (!inApp || ref == null) return
    if (typeof ref !== 'function') {
      ref.current = anchor.current
      return () => {
        ref.current = null
      }
    }
    const cleanup = ref(anchor.current)
    return typeof cleanup === 'function'
      ? cleanup
      : () => {
          ref(null)
        }
  }, [ref, inApp])
  if (!inApp) {
    return (
      <a
        ref={ref}
        href={href}
        onMouseEnter={onMouseEnter}
        onFocus={onFocus}
        onTouchStart={onTouchStart}
        {...rest}
      >
        {rest.children}
      </a>
    )
  }
  return (
    <Link
      // oxlint-disable-next-line app/link-ref -- a ref object: the cleanup of the caller's ref runs in the effect above
      ref={anchor}
      to={href}
      state={buildBackState(location)}
      onMouseEnter={(event: MouseEvent<HTMLAnchorElement>) => {
        prefetchRoute(href)
        onMouseEnter?.(event)
      }}
      onFocus={(event: FocusEvent<HTMLAnchorElement>) => {
        prefetchRoute(href)
        onFocus?.(event)
      }}
      onTouchStart={(event: TouchEvent<HTMLAnchorElement>) => {
        prefetchRoute(href)
        onTouchStart?.(event)
      }}
      {...rest}
    />
  )
}
