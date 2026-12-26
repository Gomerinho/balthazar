# Feature: Theme persistence + theme-adaptive rendering (dark / light / system)

> Last updated: 2026-12-26

## Context

Users can choose between dark, light, and system themes in Settings. Without persistence, the selected theme was lost on every page refresh because the DOM class was only applied when `SettingsPage` was mounted — all other pages loaded with no `.dark` class on `<html>`. Beyond persistence, individual assets and UI primitives must also render correctly in both palettes — see *Theme-adaptive rendering* below.

## How it works

Theme is stored in `localStorage` under the key `'theme'` (`'light' | 'dark' | 'system'`). On every page load, the external script `frontend/public/theme-init.js` (loaded `<script src="/theme-init.js">` in `index.html`, before `main.tsx`) reads that value and adds the `dark` class to `<html>` before any CSS or JS runs (preventing flash of unstyled content). React then picks up an already-correct DOM.

### Key files

- `frontend/index.html` + `frontend/public/theme-init.js` — pre-paint script that applies the `.dark` class immediately on load
- `frontend/src/lib/theme.ts` — **the live applier**: shared helpers `getStoredTheme`, `applyTheme`, `initSystemThemeListener`
- `frontend/src/hooks/use-dark-theme.ts` — observes the root `.dark` class for components that need the applied palette in JavaScript
- `frontend/src/components/shared/Toaster.tsx` — passes the applied palette to Sonner through `useDarkTheme()`
- `frontend/src/main.tsx` — calls `initSystemThemeListener()` + `applyTheme(getStoredTheme())` once at startup
- `frontend/src/pages/settings/sections/AppearanceSection.tsx` — the theme control in Settings → Appearance, reads/writes via `lib/theme`
- `frontend/src/index.css` — CSS variables under `:root` (light, `@custom-variant dark (&:is(.dark *))`) and `.dark` (dark)
- Theme-adaptive assets/components: `BalthazarWordmark.tsx` (used in `AppSidebar.tsx`, `ConnectionGuard.tsx`, `ErrorBoundary.tsx`), `frontend/src/components/ui/dropdown-menu.tsx` (popover panel)

### Flow

```text
Page load
  └─ theme-init.js (external script loaded from index.html)
       └─ reads localStorage('theme')
       └─ adds .dark to <html> if needed   ← happens before any CSS paints

React mounts
  └─ main.tsx: initSystemThemeListener()
       └─ watches matchMedia change
       └─ re-applies theme when OS preference changes (only if theme = 'system')

User changes theme (AppearanceSection)
  └─ setTheme(value)
  └─ useEffect → applyTheme(theme)
       └─ toggles .dark class on document.documentElement
       └─ writes to localStorage('theme')
```

### Theme-adaptive rendering

Some UI needs explicit handling beyond the `.dark` token swap:

- **The Balthazar wordmark.** `BalthazarWordmark` (`frontend/src/components/shared/BalthazarWordmark.tsx`) inlines `frontend/src/assets/balthazar-wordmark.svg?raw` inside a `text-foreground` wrapper. Its letters use `fill="currentColor"`, the beak keeps its fixed gold, and the frame of the glasses is `--wordmark-frame`, a pale blue on dark where the ink outline would vanish. `BalthazarLockup` adds the tagline on the pages outside the app (`PublicPage`).
- **Dropdown popover panel.** `DropdownMenuContent`/`DropdownMenuSubContent` must *not* hardcode a `dark` class — Radix portals the panel under `<html>`, which already carries `.dark` in dark mode, so the panel inherits the correct palette automatically.
- **Toast notifications.** The Toaster uses `useDarkTheme()` to pass an explicit `dark` or `light` theme to Sonner. The hook observes the root class with `useSyncExternalStore` and a `MutationObserver`, so existing toasts follow Settings changes and system-mode updates without remounting. Reading the applied class keeps toasts consistent when the selected theme differs from the OS. No separate theme provider is needed.
- **Toasts over a dialog.** An open Astryx dialog is a modal `<dialog>` in the top layer, which covers the page and leaves it inert, so a toast drawn in `<body>` (an Undo, a failed sync) would sit behind it. The Toaster renders into a node of its own, a `popover="manual"` element (`.picsou-toast-host`, no box of its own), that moves into the latest open modal and back to `<body>` once the last one closes, entering the top layer again after each move. React keeps rendering into the same node, so a toast and its timer survive the move; Astryx's own toasts work the same way.
- **Dark surfaces.** The dark theme is navy, not black: the page is `#0B1936` and each surface nearer the
  eye is one step lighter (card `#162647`, popover `#1D3058`, muted fills `#243861`). `index.css` sets them for Tailwind and
  `astryx/theme.ts` for Astryx's own surfaces; `design-guardrails.test.ts` keeps the two in step.
- **The main action.** `--primary` is navy on light and gold on dark. Buttons use `--cta` instead, gold in both,
  because gold cannot be text or a thin mark on a white page.
- **Chart strokes and destructive tints.** No scrollbar is drawn in either theme (see [sidebar-navigation.md](sidebar-navigation.md#scrolling)). Both `:root` and `.dark` order `--chart-1..5` from highest to lowest contrast against `--card`, clearing WCAG 3:1 over both the card and the `--chart-area-opacity` net-worth wash; Recharts `<ReferenceLine>` labels explicitly pass `fill: 'var(--muted-foreground)'`; `--destructive` clears WCAG AA (4.5:1) over `bg-destructive/10` and `hover:bg-destructive/20` in both themes. Enforced by `frontend/src/theme-contrast.test.ts`.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| `frontend/public/theme-init.js` loaded before `main.tsx` | Runs before CSS/JS, zero FOUC | Initialize in `main.tsx` (too late, React hasn't painted yet) |
| Shared `frontend/src/lib/theme.ts` | Single, app-wide source of truth for applyTheme logic | Keep helpers in SettingsPage (breaks on other pages); a React `ThemeProvider` context (a duplicate `theme-provider.tsx` was tried, left unwired, and removed in 1.0.0) |
| System listener in `main.tsx` | Active on all pages, not just Settings | Listener inside SettingsPage (stopped working when page unmounted) |
| CSS classes on `<html>` + Tailwind variables | Standard Tailwind dark mode approach | Zustand-stored theme driving conditional class props (complex, no FOUC protection) |
| `useDarkTheme()` for Sonner | Reuses the applied palette and follows root-class changes | An independent OS-based theme or a second theme provider, which can disagree with Settings |
| Inline SVG wordmark (`BalthazarWordmark`) | Letter paths use `fill="currentColor"` to follow `text-foreground` across themes while preserving the beak's gold | Rendering via `<img src=…>` with a monochrome filter (flattens the beak to black/white); shipping separate light/dark SVG files |

## Gotchas / Pitfalls

- **The external script must stay in `<head>` before any stylesheet link.** Moving it to `<body>` or after stylesheets causes a brief flash in dark mode on page load.
- **`initSystemThemeListener` registers a persistent event listener** — it must only be called once (currently in `main.tsx`). Calling it inside a component would add a new listener on every mount.
- **`localStorage.getItem('theme')` can return `null`** (first visit) — `getStoredTheme` defaults to `'system'` in that case, matching the external script which also defaults to system.
- Tailwind dark mode is configured via the `dark` class on the root element (not `media` strategy) — if this changes, `theme-init.js` and `applyTheme` need to be updated.
- **Never hardcode a literal `dark` (or `light`) class in a `className`/`cn()` string.** Tailwind v4's `@custom-variant dark (&:is(.dark *))` makes any element *carrying* `dark` resolve the dark token palette regardless of the active theme. This caused the My Account dropdown to render black in light mode (`bg-popover` pinned to the near-black dark value). Use `dark:` *variants* for per-theme overrides, never the bare class. As of 1.0.0 the dropdown was the only offender; the remaining absolute colours (`bg-black/80` modal overlays, `text-white` labels over coloured chart segments, the 2FA QR's `bg-white`) are intentionally theme-agnostic.
- **Always render the brand logo via `<BalthazarWordmark />`** (never as an `<img>` or with a monochrome CSS filter): the inline SVG relies on `text-foreground` for its `currentColor` letters while keeping the beak intact in both themes.

## Tests

`frontend/src/components/shared/Toaster.test.tsx` renders the real Sonner Toaster and checks:

- Dark app theme with a light OS preference.
- Light app theme with a dark OS preference.
- Live changes between light, dark, and system themes while a notification is visible.
- The toast node moving into an open modal dialog, into a dialog opened over it, and back to `<body>` when they close, including a dialog unmounted while open.

Run with `cd frontend && bun run test src/components/shared/Toaster.test.tsx`.

Manual verification for persistence and the remaining theme-adaptive UI:

1. Set Dark → refresh → stays dark on any page
2. Set System → toggle OS dark mode → page reacts without reload
3. In **light** mode: the `BalthazarWordmark` letters are dark (`text-foreground`) around the gold beak (sidebar, connection/error screens) and the My Account dropdown panel is light
4. In **dark** mode: the `BalthazarWordmark` letters are light (`text-foreground`) around the same gold beak and the dropdown panel is dark
