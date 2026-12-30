"""Playwright helpers. Not imported by the package: the Revolut image has no Playwright."""

import asyncio
import time

from playwright.async_api import Error as PlaywrightError, Locator, Page


async def first_visible(page: Page, selectors: list[str], timeout_seconds: float = 0) -> Locator | None:
    """The first of `selectors` on screen, or None once `timeout_seconds` have passed for all of them together.

    Without a timeout it looks once, for a caller that polls. `Locator.is_visible(timeout=...)` never
    waits: Playwright ignores the argument.
    """
    deadline = time.monotonic() + timeout_seconds
    while True:
        for selector in selectors:
            locator = page.locator(selector).first
            try:
                if await locator.is_visible():
                    return locator
            except PlaywrightError:  # the page is navigating
                continue
        if time.monotonic() >= deadline:
            return None
        await asyncio.sleep(0.1)
