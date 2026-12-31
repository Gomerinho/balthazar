import { startTransition, useLayoutEffect, useRef, useState } from 'react'

const FOCUSABLE = 'button, [tabindex="0"]'

/**
 * A long list drawn a batch at a time: `limit` rows, one more batch per `showMore`, back to the
 * first batch when `view` (the search, the filter) changes. Totals and bulk actions read the whole
 * list, never the drawn slice.
 *
 * With `listRef` on the element holding the rows, the focus follows to the first row added: the
 * button moves down past the new rows, or goes away with the last batch.
 */
export function useBatches<T extends HTMLElement>(size: number, view: string, rowSelector: string) {
  const [state, setState] = useState({ view, limit: size })
  if (state.view !== view) setState({ view, limit: size })
  const limit = state.view === view ? state.limit : size

  const listRef = useRef<T>(null)
  const focusFrom = useRef<number | null>(null)

  useLayoutEffect(() => {
    const from = focusFrom.current
    if (from == null) return
    focusFrom.current = null
    const rows = [...(listRef.current?.querySelectorAll<HTMLElement>(rowSelector) ?? [])]
    for (const row of rows.slice(from)) {
      const target = row.matches(FOCUSABLE) ? row : row.querySelector<HTMLElement>(FOCUSABLE)
      if (!target) continue
      target.focus({ preventScroll: true })
      return
    }
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- the rows drawn by the new limit are the trigger
  }, [limit, rowSelector])

  const showMore = () => {
    focusFrom.current = limit
    startTransition(() => setState({ view, limit: limit + size }))
  }

  return { limit, listRef, showMore }
}
