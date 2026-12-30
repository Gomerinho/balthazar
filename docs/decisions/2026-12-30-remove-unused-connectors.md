# Remove the American Express, BNP Paribas, Bricks and La Première Brique connectors

> 2026-12-30

## Context

The maintainer uses none of these four banks and has no data from them. A connector nobody can run
against a real account cannot be checked when the bank changes its site, and it still costs a
sidecar, a browser image and every change to the shared code.

## Decision

Their sidecars, backend connectors, routes and screens are removed, with what served them only:
the Camoufox base image, the crowdfunding loan screens and routes (only La Première Brique wrote
them) and the AMEX parts of the shared remote browser.

What is stored stays readable. An account of one of these banks is an ordinary account, and the
rules that value it (`LPB-` lines are never quoted, BNP totals win over a partial market total,
their transaction keys stay recognised) are kept. No migration: the tables and columns stay, their
session rows are simply never read.

BNP Paribas and Hello bank! through Enable Banking are unchanged.

## Trade-offs

- A connector that comes back is taken from the Git history and checked on a real account.
- An install that had connected one of these banks keeps its encrypted session, and AMEX its stored
  login, in `sidecar_session` until the member is deleted: no screen removes them any more.
- Loans already imported stay in `crowdfunding_loan`, which no screen reads.
