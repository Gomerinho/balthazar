import { useState } from 'react'
import { GlobeIcon } from '@phosphor-icons/react'

/**
 * Codes that name a country: `XA` to `XZ` are private in ISO 3166-1 (`XU` is « unlisted » here),
 * Kosovo's `XK` aside.
 */
const COUNTRY_CODE = /^(?:XK|(?!X)[A-Z]{2})$/

/**
 * A country's flag beside its name, from the SVGs bundled in `public/flags` (flag-icons 7.8.0, MIT):
 * an emoji flag shows as two letters on Windows. Decorative, since the name is always written next
 * to it. What has no flag (the remainder, unlisted, an unmapped label) gets a neutral globe of the
 * same size, so the names stay aligned. Round, as the bank and holding logos are.
 */
export function CountryFlag({ code }: { code: string | null }) {
  const [failedCode, setFailedCode] = useState<string | null>(null)

  if (!code || !COUNTRY_CODE.test(code) || code === failedCode) {
    return (
      <span
        aria-hidden
        data-slot="country-flag-fallback"
        className="flex size-4.5 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground"
      >
        <GlobeIcon className="size-3" />
      </span>
    )
  }
  return (
    <img
      src={`/flags/${code.toLowerCase()}.svg`}
      alt=""
      width={18}
      height={18}
      loading="lazy"
      // The ring closes a white flag (Japan's) on a light page.
      className="size-4.5 shrink-0 rounded-full ring-1 ring-border"
      onError={() => setFailedCode(code)}
    />
  )
}
