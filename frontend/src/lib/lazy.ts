import {
  createContext,
  createElement,
  useContext,
  useLayoutEffect,
  useState,
  type ComponentProps,
  type ComponentType,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from 'react'
import { retryChunkError } from './chunk-reload'

/** Counts the components of a boundary whose code has not arrived. */
const Waiting = createContext<Dispatch<SetStateAction<number>>>(() => {})

/**
 * Shows `fallback` until the code of every lazy component below has arrived, then all of them at
 * once. Not `Suspense`, which React keeps on screen for at least 300 ms.
 */
export function LazyBoundary({ fallback, children }: { fallback: ReactNode; children: ReactNode }) {
  const [waiting, setWaiting] = useState(0)
  return createElement(
    Waiting,
    { value: setWaiting },
    waiting > 0 && fallback,
    // What surrounds a component still loading must not show before it.
    createElement('div', { className: waiting > 0 ? 'hidden' : 'contents' }, children),
  )
}

/**
 * `React.lazy` without the wait: a component mounts immediately once its code is there, and as soon
 * as it arrives otherwise. A chunk that vanished after an update reloads the page once, before the
 * failure reaches the crash screen. The placeholder is the nearest `LazyBoundary`'s.
 */
// oxlint-disable-next-line typescript/no-explicit-any -- matches React.lazy's own generic signature
export function lazy<T extends ComponentType<any>>(load: () => Promise<{ default: T }>) {
  type Module = { default: T }
  let ready: Module | null = null
  let pending: Promise<Module> | undefined

  function preload() {
    // Share code only. Queries and page state still belong to each guarded mount.
    pending ??= load().then(
      (mod) => {
        ready = mod
        return mod
      },
      (error: unknown) => {
        pending = undefined
        throw error
      },
    )
    return pending
  }

  function Lazy(props: ComponentProps<T>) {
    const [result, setResult] = useState<Module | { error: unknown } | null>(() => ready)
    const setWaiting = useContext(Waiting)

    // Before the paint, so that the boundary never shows a frame with a hole in it.
    useLayoutEffect(() => {
      if (result) return

      // An abandoned navigation can warm the module, but must never mount
      // its component or handle its rejection on behalf of a different screen.
      let current = true
      setWaiting((count) => count + 1)
      const stopWaiting = () => {
        if (current) setWaiting((count) => count - 1)
        current = false
      }
      // Stops waiting in the render that mounts the component: a dialog that opens
      // inside a boundary still hidden cannot take the focus.
      const settle = (settled: Module | { error: unknown }) => {
        if (!current) return
        setResult(settled)
        stopWaiting()
      }
      void preload().then(settle, (error: unknown) => {
        // While the page reloads, the placeholder stays.
        if (current && !retryChunkError(error)) settle({ error })
      })
      return stopWaiting
    }, [result, setWaiting])

    if (!result) return null
    if ('error' in result) throw result.error
    const Component: ComponentType<ComponentProps<T>> = result.default
    return createElement(Component, props)
  }

  Lazy.preload = preload
  return Lazy
}
