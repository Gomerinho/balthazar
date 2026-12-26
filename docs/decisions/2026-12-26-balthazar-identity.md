# ADR: Balthazar is the name on screen, Picsou stays in the code

> Date: 2026-12-26
> Status: ✅ Active

## Context

This fork takes its own name, logo and palette. It still merges the work of the upstream project, Picsou, whose name
is in thousands of places: environment variables, cookies, database names, the archive format, CSS classes, file names.

## Decision

1. **What a member sees in the web app says Balthazar**: logo, icons, page title, manifest, the four locales, the
   default MFA issuer.
2. **Internal identifiers keep `picsou`**: `PICSOU_*` variables, `.picsou-archive`, `picsou-*` classes, the Astryx
   theme name, the "Picsou Text" font family, the sidecar headers.
3. **Text about the upstream project keeps its name**: the telemetry consent (reports go to the Picsou developers),
   links to its repository, past release notes.
4. **The desktop shell is unchanged.** Its name is tied to its installer and updates, and its macOS icon
   (`Assets.car`) can only be compiled with Xcode. The app still calls it Picsou Desktop.

## Alternatives considered

### Rename everything

- **Pros**: one name.
- **Cons**: breaks existing installs (variables, archives) and makes every upstream merge a conflict.

### Gold as `--primary` in both themes

- **Pros**: one token for the brand.
- **Cons**: `--primary` also colours text and thin marks, where gold on white measures 1.8:1.

## Trade-offs accepted

The four locale files conflict with upstream when it edits a sentence that names the app.

## Consequences

After an upstream merge, look for new "Picsou" sentences in `frontend/src/i18n/locales/`.
