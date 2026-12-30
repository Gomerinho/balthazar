import taglineSvg from '@/assets/balthazar-tagline.svg?raw'
import wordmarkSvg from '@/assets/balthazar-wordmark.svg?raw'
import { cn } from '@/lib/utils'

interface BalthazarWordmarkProps {
  className?: string
}

/**
 * Brand wordmark rendered inline from `balthazar-wordmark.svg`, so its letters
 * (`fill="currentColor"`) follow the theme through `text-foreground` while the beak keeps its gold.
 * The frame of the glasses is `--wordmark-frame`: ink on a light page, a pale blue on the navy one,
 * where ink would disappear. The SVG carries `role="img"` and its name.
 */
export function BalthazarWordmark({ className }: BalthazarWordmarkProps) {
  return (
    <span
      className={cn(
        'inline-block aspect-[1572/258] shrink-0 text-foreground select-none [&_svg]:block [&_svg]:size-full',
        className,
      )}
      // oxlint-disable-next-line react/no-danger -- the logo's own file, inline so that it follows the theme
      dangerouslySetInnerHTML={{ __html: wordmarkSvg }}
    />
  )
}

/**
 * The wordmark over its line, "Gestion de patrimoine", for the pages outside the app. The line is
 * part of the logo, so it stays in French in every language and is hidden from assistive technology.
 */
export function BalthazarLockup({ className }: BalthazarWordmarkProps) {
  return (
    <span className={cn('flex flex-col items-center gap-2.5', className)}>
      <BalthazarWordmark className="w-full" />
      <span
        aria-hidden
        className="w-[68%] text-foreground select-none [&_svg]:block [&_svg]:w-full"
        // oxlint-disable-next-line react/no-danger -- the logo's own file, inline so that it follows the theme
        dangerouslySetInnerHTML={{ __html: taglineSvg }}
      />
    </span>
  )
}
