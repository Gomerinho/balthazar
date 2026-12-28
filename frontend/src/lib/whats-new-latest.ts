export type WhatsNewLocale = 'fr' | 'en' | 'de' | 'es'

export interface WhatsNewRelease {
  version: string
  date: string
  summary: Record<WhatsNewLocale, string>
  highlights: Record<WhatsNewLocale, string[]>
}

export const PICSOU_GITHUB_URL = 'https://github.com/Gomerinho/balthazar'
export const PICSOU_RELEASES_URL = 'https://github.com/Gomerinho/balthazar/releases'

/** GitHub page of one release; tags are bare versions such as `1.3.3`. */
export function releaseNotesUrl(version: string): string {
  return `${PICSOU_RELEASES_URL}/tag/${version}`
}

export const PICSOU_UPDATE_COMMAND = 'docker compose pull && docker compose up -d'

/**
 * Latest release highlights shown in the sidebar "Nouveautés" / "What's new" card.
 *
 * Keep only the current release here so the entry bundle stays small; when cutting a new
 * version, move the previous `LATEST_WHATS_NEW` entry to the top of `WHATS_NEW_ARCHIVE`
 * in `whats-new-archive.ts` and replace `LATEST_WHATS_NEW` with the new release.
 */
export const LATEST_WHATS_NEW: WhatsNewRelease = {
  version: '1.4.0',
  date: '2026-12-28',
  summary: {
    fr: 'Votre application s’appelle désormais Balthazar, avec un nouveau logo et de nouvelles couleurs. Les courbes de vos placements sont aussi plus justes.',
    en: 'Your app is now called Balthazar, with a new logo and new colours. The curves of your investments are also more accurate.',
    de: 'Ihre App heißt jetzt Balthazar, mit neuem Logo und neuen Farben. Auch die Kurven Ihrer Anlagen sind genauer.',
    es: 'Su aplicación se llama ahora Balthazar, con un nuevo logotipo y nuevos colores. Las curvas de sus inversiones también son más exactas.',
  },
  highlights: {
    fr: [
      'Fortuneo : les liquidités de votre PEA et de votre compte-titres comptent dans leur courbe passée. L’assurance-vie et le PER sont aussi importés.',
      'Un titre vendu depuis est valorisé aux prix de vos ordres. Les courbes déjà faussées par une division d’actions sont corrigées une fois, au premier démarrage.',
      'Quand un titre sans cours laisse un trou dans la courbe, la page du compte le nomme et vous laisse indiquer un titre équivalent.',
      'Trade Republic garde le détail de chaque ordre et retrace l’historique de vos titres. Les récompenses de staking Solana et l’export Finary Crypto sont pris en charge.',
    ],
    en: [
      'Fortuneo: the cash of your PEA and securities account now counts in their past curve. Life insurance and PER are imported too.',
      'A security you have sold is valued at the prices of your orders. Curves already distorted by a share split are corrected once, at the first start.',
      'When a security without a price leaves a gap in the curve, the account page names it and lets you give an equivalent one.',
      'Trade Republic keeps the details of each order and draws the history of your securities. Solana staking rewards and the Finary Crypto export are supported.',
    ],
    de: [
      'Fortuneo: Das Guthaben Ihres PEA und Ihres Wertpapierkontos zählt jetzt in deren vergangener Kurve mit. Lebensversicherung und PER werden ebenfalls importiert.',
      'Ein inzwischen verkauftes Wertpapier wird zu den Preisen Ihrer Aufträge bewertet. Durch einen Aktiensplit verfälschte Kurven werden beim ersten Start einmalig korrigiert.',
      'Wenn ein Wertpapier ohne Kurs eine Lücke in der Kurve lässt, nennt die Kontoseite es und Sie können ein gleichwertiges angeben.',
      'Trade Republic behält die Details jedes Auftrags und zeichnet den Verlauf Ihrer Wertpapiere. Solana-Staking-Prämien und der Finary-Crypto-Export werden unterstützt.',
    ],
    es: [
      'Fortuneo: el efectivo de su PEA y de su cuenta de valores cuenta ahora en su curva pasada. También se importan el seguro de vida y el PER.',
      'Un valor ya vendido se valora a los precios de sus órdenes. Las curvas falseadas por una división de acciones se corrigen una vez, en el primer inicio.',
      'Cuando un valor sin cotización deja un hueco en la curva, la página de la cuenta lo nombra y le permite indicar uno equivalente.',
      'Trade Republic conserva los detalles de cada orden y traza el historial de sus valores. Se admiten las recompensas de staking de Solana y la exportación de Finary Crypto.',
    ],
  },
}

export function resolveWhatsNewLocale(language: string | undefined): WhatsNewLocale {
  const code = (language ?? 'en').toLowerCase().slice(0, 2)
  if (code === 'fr' || code === 'en' || code === 'de' || code === 'es') return code
  return 'en'
}

export function getLatestWhatsNew(): WhatsNewRelease {
  return LATEST_WHATS_NEW
}
