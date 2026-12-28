import { useState, type ReactNode } from 'react'
import { cn } from '@/lib/utils'

interface LogoImageProps {
  src: string | null | undefined
  /** Blank when the name is written beside the logo. */
  alt: string
  /** Drawn until the image has loaded, and for good when there is none or it fails. */
  fallback: ReactNode
  /** The box: its size, its corners, the look of the fallback. */
  className?: string
}

/** A logo in a fixed box, so that a missing or broken image never moves or tears the row. */
export function LogoImage({ src, alt, fallback, className }: LogoImageProps) {
  // The address that loaded, not a flag: a new `src` starts from its fallback and is tried again.
  const [loaded, setLoaded] = useState<string | null>(null)
  const shown = !!src && loaded === src
  return (
    <span
      className={cn(
        'relative flex size-6 shrink-0 items-center justify-center overflow-hidden rounded-full select-none',
        className,
      )}
    >
      {!shown && <span aria-hidden>{fallback}</span>}
      {src && (
        <img
          key={src}
          src={src}
          alt={alt}
          loading="lazy"
          decoding="async"
          onLoad={() => setLoaded(src)}
          className={cn('absolute inset-0 size-full object-contain', !shown && 'opacity-0')}
        />
      )}
    </span>
  )
}
