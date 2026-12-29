import { defineTheme } from '@astryxdesign/core/theme'
import { themePalette } from '@astryxdesign/core/palette'
import { neutralTheme } from '@astryxdesign/theme-neutral/built'
import { picsouIcons } from './icons'

/**
 * Balthazar's Astryx theme: the neutral theme in Balthazar's navy and gold (DESIGN.md §2), Picsou
 * Text (index.css) for text, Libre Franklin for headings, and Phosphor for every icon slot. The
 * theme keeps its internal name, `picsou`, as every other internal identifier of the fork does.
 *
 * This is the source. The app loads the compiled `picsou.js` and `picsou.css` beside it: run
 * `bun run theme` after changing it, and commit the outputs; `make check-frontend` fails while
 * they are stale (`check-theme`).
 *
 * The accent is pinned in both modes rather than left to the palette's contrast pick: navy on a
 * light page, gold on a dark one, the same as `--primary` in index.css, whose contrast
 * `theme-contrast.test.ts` measures. Change them together.
 */
export const picsouTheme = defineTheme({
  name: 'picsou',
  extends: neutralTheme,
  palette: themePalette({
    accent: '#0B1936',
    neutral: '#64748B',
    danger: '#D92D20',
    recipe: 'astryx-oklch-v2',
  }),
  typography: {
    heading: { family: 'Libre Franklin Variable', fallbacks: 'system-ui, sans-serif' },
    body: { family: 'Picsou Text', fallbacks: "'Hubot Sans Variable', system-ui, sans-serif" },
  },
  tokens: {
    '--color-accent': ['#0B1936', '#FFB000'],
    '--color-on-accent': ['#FFFFFF', '#0B1936'],
    // Links and accent text: the information blue on a light page, gold on a dark one, where that
    // blue falls under 3:1.
    '--color-text-accent': ['#2563EB', '#FFD447'],
    '--color-icon-accent': ['#2563EB', '#FFD447'],
    '--focus-outline-color': ['#2563EB', '#FFD447'],
    // Information takes the pale blue of the glasses, vigilance the amber. Both name a state, never
    // an action: actions are gold (the primary button below).
    '--color-info': ['#2563EB', '#D9EEFF'],
    '--color-on-info': ['#FFFFFF', '#0B1936'],
    '--color-info-muted': ['#D9EEFF', '#D9EEFF24'],
    '--color-on-info-muted': ['#0B1936', '#D9EEFF'],
    '--color-text-info': ['#1D4ED8', '#D9EEFF'],
    '--color-icon-info': ['#2563EB', '#D9EEFF'],
    '--color-border-info': ['#B5D6F2', '#4B6796'],
    '--color-warning': ['#F59E0B', '#F59E0B'],
    '--color-on-warning': ['#0B1936', '#0B1936'],
    '--color-warning-muted': ['#FEF3D6', '#F59E0B29'],
    '--color-on-warning-muted': ['#6B3A00', '#FFDFA0'],
    '--color-text-warning': ['#92500A', '#FBBF4D'],
    '--color-icon-warning': ['#92500A', '#FBBF4D'],
    '--color-border-warning': ['#F3CF8E', '#8A6420'],
    // Success is the green of a gain, and only that: fills take #10B981, text and icons the step
    // of the same family that reads (emerald-700 / emerald-400, POSITIVE_AMOUNT_CLASS).
    '--color-success': ['#10B981', '#10B981'],
    '--color-on-success': ['#0B1936', '#0B1936'],
    '--color-success-muted': ['#10B98124', '#10B98129'],
    '--color-on-success-muted': ['#064E3B', '#A7F3D0'],
    '--color-text-success': ['#047857', '#34D399'],
    '--color-error': ['#DC2626', '#EF4444'],
    // Surfaces, the same steps as index.css. Light: white cards on the off-white page. Dark: a navy
    // page, each surface nearer the eye one step lighter, so tracks and hovers show on a card.
    '--color-background-surface': ['#F7F9FC', '#0B1936'],
    '--color-background-body': ['#F7F9FC', '#0B1936'],
    '--color-background-card': ['#FFFFFF', '#162647'],
    '--color-background-popover': ['#FFFFFF', '#1D3058'],
    '--color-background-muted': ['#EEF2F8', '#243861'],
    // Quiet fills and tracks, in the same navy tint as the surfaces rather than grey.
    '--color-neutral': ['#0B193612', '#FFFFFF1A'],
    '--color-track': ['#BCC7D8', '#4A5D85'],
    '--color-background-gray': ['#E1E7F1', '#2C426E'],
    '--color-text-primary': ['#0B1936', '#F7F9FC'],
    '--color-text-secondary': ['#4A5875', '#A9B8D3'],
    '--color-icon-primary': ['#0B1936', '#F7F9FC'],
    '--color-icon-secondary': ['#4A5875', '#A9B8D3'],
  },
  components: {
    // The one gold element of a light page: the main action, with navy ink (index.css, --cta).
    button: {
      'variant:primary': {
        backgroundColor: 'var(--cta)',
        color: 'var(--cta-foreground)',
        ':hover': { backgroundColor: 'var(--cta-hover)' },
      },
    },
    // The neutral theme greys the days of the month and sets the picked ones and the current page
    // in semibold: `revert-layer` keeps Astryx's own ink and weight. Its selectors are repeated
    // as they are, so that each one is replaced.
    'calendar-day': {
      base: {
        ':where(:not(:disabled, [aria-disabled="true"], [data-in-range="in-range"], [data-selected="selected"]))':
          { color: 'revert-layer' },
        ':hover:where(:not([data-selected="selected"]))': {
          color: 'revert-layer',
          fontWeight: 'revert-layer',
        },
      },
      'in-range': {
        ':where(:not(:disabled, [aria-disabled="true"]))': { fontWeight: 'revert-layer' },
      },
      selected: {
        ':where(:not(:disabled, [aria-disabled="true"]))': { fontWeight: 'revert-layer' },
      },
    },
    'pagination-item': { selected: { fontWeight: 'revert-layer' } },
  },
  icons: picsouIcons,
})
