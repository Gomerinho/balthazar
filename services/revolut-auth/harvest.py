"""
Revolut account harvest: the API reads and the parsing of what they return.

Pure data path, separate from the login and browser lifecycle (remote.py). Every read goes through
`api_call(page, ...)`, where `page` is the httpx caller of session.py. It takes that caller and the
device id, and returns `{"accounts": [...]}`.
"""

import logging
import math
import re
from collections import Counter
from collections.abc import Callable
from datetime import UTC, datetime
from typing import Any, Protocol

from fastapi import HTTPException

# Same logger object as main.py's `configure_logging("revolut-auth")`, which owns the handler setup.
log = logging.getLogger("revolut-auth")

# Sized for the smallest page seen live (three rows, one of them read again): about 1,000 rows for
# one pocket in the window.
MAX_TRANSACTION_PAGES = 500
TRANSACTION_WINDOW_DAYS = 90

NOISE_POCKET_TYPES = {"MERCHANT", "REVX_FIAT"}
FIAT_FALLBACK = {
    "EUR",
    "USD",
    "GBP",
    "CHF",
    "JPY",
    "CAD",
    "AUD",
    "SEK",
    "NOK",
    "DKK",
    "PLN",
    "CZK",
    "HUF",
    "RON",
    "BGN",
    "TRY",
    "ZAR",
    "SGD",
    "HKD",
    "NZD",
    "MXN",
    "ILS",
    "AED",
    "THB",
}


class Caller(Protocol):
    async def call(
        self, path: str, device_id: str, method: str = "GET", params: dict[str, Any] | None = None
    ) -> dict[str, Any]: ...


def _pick(d: dict[str, Any] | None, *keys: str, default: Any = None) -> Any:
    if not isinstance(d, dict):
        return default
    for k in keys:
        if k in d and d[k] is not None:
            return d[k]
    return default


# LOCAL PATCH: the yen has no minor unit, Revolut sends whole yen.
_ZERO_DECIMAL = {"JPY"}


def _balance(value: Any, currency: str, kind: str) -> float | None:
    """Revolut balances are integer MINOR units (cents): 12345 == 123.45.

    One Revolut leaves out is returned as None (never 0.0, which would overwrite the account's real
    balance and drop its wallet total). Anything malformed still fails closed.
    """
    if value is None:
        log.warning("Revolut %s without a balance: left unknown", kind)
        return None
    try:
        major = float(value) / (1.0 if str(currency).upper() in _ZERO_DECIMAL else 100.0)
    except (TypeError, ValueError, OverflowError):
        major = math.nan
    if isinstance(value, bool) or not math.isfinite(major):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    return major


def _format_changed(what: str) -> HTTPException:
    log.error("Revolut answer cannot be read: %s", what)
    return HTTPException(status_code=502, detail="UPSTREAM_FORMAT_CHANGED")


def _check_vault_balance_field(boxes: list[dict[str, Any]]) -> None:
    """A null balance is left unknown; a renamed field is caught even with a single vault."""
    if not boxes:
        return
    if not any(isinstance(mb, dict) and "balance" in mb for mb in boxes):
        raise _format_changed("no vault has a balance field")
    nested = [mb["balance"] for mb in boxes if isinstance(mb, dict) and isinstance(mb.get("balance"), dict)]
    if nested and not any("amount" in bal for bal in nested):
        raise _format_changed("no vault balance has an amount field")


def _check_pocket_balance_field(pockets: list[dict[str, Any]]) -> None:
    """A null balance is left unknown; a renamed field is caught even with a single pocket."""
    if pockets and not any(isinstance(p, dict) and ("balance" in p or "amount" in p) for p in pockets):
        raise _format_changed("no pocket has a balance field")


# ponytail: crypto scale taken from a community client (tducret/revolut-python), not from a
# captured payload; per-currency precision from /api/retail/currencies if Revolut ever differs.
# Every fiat leg is read as cents, which is wrong for 0-decimal (JPY) and 3-decimal (KWD, BHD)
# currencies. Harmless while the importer keeps only EUR legs; fix it before booking any other.
_CRYPTO_MINOR_UNITS = 100_000_000
_CURRENCY_RE = re.compile(r"^[A-Z0-9]{1,10}$")
_FIAT_CODE_RE = re.compile(r"^[A-Z]{3}$")


def _transaction_currency(raw: Any) -> str | None:
    """A leg's own currency. Absent means the pocket's; anything else malformed fails closed."""
    if raw is None:
        return None
    if not isinstance(raw, str) or not _CURRENCY_RE.match(raw.strip().upper()):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    return raw.strip().upper()


def _transaction_major(amount: float, currency: str | None, fiat: set) -> float:
    """Fiat legs are cents; a crypto leg (e.g. the source of "Exchanged to EUR") is 1e-8 units."""
    if currency in _ZERO_DECIMAL:
        return amount
    if currency is None or currency in fiat:
        return amount / 100.0
    return amount / _CRYPTO_MINOR_UNITS


# ─── Authenticated read ─────────────────────────────────────────────────────────


async def api_call(
    page: Caller, path: str, device_id: str, method: str = "GET", params: dict[str, Any] | None = None
) -> dict[str, Any]:
    """One read of the Revolut web API: `{"status": int, "data": Any}`, status 0 on a network failure."""
    return await page.call(path, device_id, method, params or {})


# ─── Harvest ────────────────────────────────────────────────────────────────


def _wallet_pockets(wallet: Any) -> tuple[str | None, list[dict[str, Any]]]:
    """A wallet and its pockets. Without the list the wallet would be shown empty."""
    pockets = wallet.get("pockets") if isinstance(wallet, dict) else None
    if not isinstance(pockets, list):
        raise _format_changed("a wallet without its list of pockets")
    shared_pockets = wallet.get("sharedPockets") or []
    if not isinstance(shared_pockets, list):
        raise _format_changed("`sharedPockets` is not a list")
    return _pick(wallet, "id", "walletId"), pockets + shared_pockets


async def _fetch_wallets(page: Caller, device_id: str) -> list[tuple[str | None, list[dict[str, Any]]]]:
    """/api/retail/wallets is a dict keyed by account type -- {"PERSONAL": [wallet,...],
    "PERSONAL_JOINT": [...], ...} -- each wallet has a `pockets` list. Prefer it (covers
    joint accounts); fall back to the singular /user/current/wallet."""
    out: list[tuple[str | None, list[dict[str, Any]]]] = []
    resp = await api_call(page, "/api/retail/wallets", device_id)
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        for group in resp["data"].values():
            if isinstance(group, list):
                out.extend(_wallet_pockets(w) for w in group)
    if not out:
        resp = await api_call(page, "/api/retail/user/current/wallet", device_id)
        if resp.get("status") == 200 and isinstance(resp.get("data"), dict) and resp["data"]:
            out.append(_wallet_pockets(resp["data"]))
    if not out:
        log.warning("no wallet found")
    return out


async def _fetch_money_boxes(page: Caller, device_id: str) -> list[dict[str, Any]]:
    seen, boxes = set(), []
    for params in ({"accountType": "PERSONAL"}, {"accountType": "PERSONAL_JOINT"}, None):
        resp = await api_call(page, "/api/retail/user/current/money-boxes", device_id, params=params)
        if resp.get("status") != 200 or not resp.get("data"):
            continue
        data = resp["data"]
        for mb in (data if isinstance(data, list) else data.get("moneyBoxes", [])) or []:
            mb_id = _pick(mb, "id")
            if mb_id and mb_id not in seen:
                seen.add(mb_id)
                boxes.append(mb)
    return boxes


async def _fetch_fiat_currencies(page: Caller, device_id: str) -> set:
    resp = await api_call(page, "/api/retail/currencies", device_id, params={"type": "fiat"})
    codes: set = set()
    if resp.get("status") == 200 and resp.get("data"):
        data = resp["data"]
        items = data if isinstance(data, list) else (list(data.values()) if isinstance(data, dict) else [])
        for it in items:
            c = (
                it
                if isinstance(it, str)
                else _pick(it, "code", "currency", "isoCode", "id")
                if isinstance(it, dict)
                else None
            )
            if isinstance(c, str) and _FIAT_CODE_RE.match(c.strip().upper()):
                codes.add(c.strip().upper())
    # A set without EUR is not a fiat list we can trust: it would read EUR legs as crypto.
    return codes if "EUR" in codes else set(FIAT_FALLBACK)


async def _fetch_iban(page: Caller, device_id: str, wallet_id: str, currency: str) -> str | None:
    resp = await api_call(
        page,
        "/api/retail/bank-accounts/account-details",
        device_id,
        params={"currency": currency, "pocketType": "CURRENT", "locale": "fr-FR", "walletId": wallet_id},
    )
    if resp.get("status") == 200 and isinstance(resp.get("data"), dict):
        return _pick(resp["data"], "iban", "IBAN")
    return None


def _timestamp_ms(value: Any) -> float | None:
    """A millisecond timestamp, or None when the value is not a positive finite number."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except (OverflowError, ValueError):
        return None
    return number if math.isfinite(number) and number > 0 else None


async def _transactions_page(page: Caller, device_id: str, pocket_id: str, to: int) -> list[Any]:
    """One page of `transactions/last`: the rows created strictly before `to`, newest created first."""
    resp = await api_call(
        page, "/api/retail/user/current/transactions/last", device_id, params={"internalPocketId": pocket_id, "to": to}
    )
    if not isinstance(resp, dict) or resp.get("status") != 200:
        raise HTTPException(status_code=502, detail="UPSTREAM_UNAVAILABLE")
    data = resp.get("data")
    if isinstance(data, list):
        return data
    if isinstance(data, dict) and isinstance(data.get("transactions"), list):
        return data["transactions"]
    raise HTTPException(status_code=502, detail="INVALID_DATA")


def _minor_amount(row: dict[str, Any], field: str) -> float:
    """A figure of a transaction in minor units, 0 when absent. Anything malformed fails closed."""
    raw = _pick(row, field, default=0)
    if isinstance(raw, bool) or not isinstance(raw, (int, float)):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    try:
        value = float(raw)
    except (OverflowError, ValueError):
        raise HTTPException(status_code=502, detail="INVALID_DATA") from None
    if not math.isfinite(value):
        raise HTTPException(status_code=502, detail="INVALID_DATA")
    return value


async def _fetch_transactions(
    page: Caller, device_id: str, pocket_id: str, fiat: set | None = None
) -> list[dict[str, Any]]:
    """The pocket's transactions created in the last TRANSACTION_WINDOW_DAYS days.

    `transactions/last` pages on `createdDate`: `to` is an exclusive bound on it and the newest created
    row comes first (seen live). So the cursor and the window both follow `createdDate`. A payment
    settles after it was created, sometimes days after: moving the cursor with the booking date made the
    next page overlap the last one and stalled the read. The booking date of a row is still its
    `completedDate`, else `startedDate`. A row without `createdDate` pages on its booking timestamp.

    Each next page asks again for the instant the last one ended on (`to` = oldest + 1): rows created in
    the same millisecond, such as the two legs of an exchange, are not lost when a page cuts between
    them. Rows read twice are dropped by `seen`. A one-row page cannot hold two rows of one instant,
    so there the bound stays exclusive."""
    fiat = fiat or FIAT_FALLBACK
    now_ms = int(datetime.now(UTC).timestamp() * 1000)
    cutoff = now_ms - TRANSACTION_WINDOW_DAYS * 24 * 3600 * 1000
    out, seen, to, largest_page, paged_on_booking_date = [], set(), now_ms, 0, False
    for page_number in range(MAX_TRANSACTION_PAGES):
        batch = await _transactions_page(page, device_id, pocket_id, to)
        if not batch:
            break
        largest_page = max(largest_page, len(batch))
        new_count, oldest = 0, math.inf
        for t in batch:
            if not isinstance(t, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            tid = _pick(t, "id")
            if not isinstance(tid, str) or not tid.strip():
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            ts = _timestamp_ms(_pick(t, "completedDate", "startedDate"))
            if ts is None:
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            try:
                date = datetime.fromtimestamp(ts / 1000, tz=UTC).strftime("%Y-%m-%d")
            except (OverflowError, OSError, ValueError):
                raise HTTPException(status_code=502, detail="INVALID_DATA") from None
            if t.get("createdDate") is None:
                created, paged_on_booking_date = ts, True
            else:
                created = _timestamp_ms(t["createdDate"])
                if created is None:
                    raise HTTPException(status_code=502, detail="INVALID_DATA")
            oldest = min(oldest, created)
            merchant = t.get("merchant")
            if merchant is None:
                merchant = {}
            if not isinstance(merchant, dict):
                raise HTTPException(status_code=502, detail="INVALID_DATA")
            # `amount` leaves the fee out: a plan fee is an amount of 0 with the whole price in `fee`
            # (2026-12-30, the balance fell by the price of the plan and the row said 0).
            amount = _minor_amount(t, "amount") - _minor_amount(t, "fee")
            # Both legs of an exchange can sit in one pocket's feed under one id. Keyed by id
            # alone, whichever came first won, and the EUR leg was lost when it came second.
            currency = _transaction_currency(t.get("currency"))
            if (tid, currency) in seen:
                continue
            seen.add((tid, currency))
            new_count += 1
            if created < cutoff:
                continue
            out.append(
                {
                    "externalId": tid,
                    "date": date,
                    "description": _pick(t, "description") or _pick(merchant, "name") or "",
                    "amount": _transaction_major(amount, currency, fiat),
                    "currency": currency,
                    "counterparty": _pick(merchant, "name"),
                    "_sourceType": _pick(t, "type"),
                    "_hasAmount": _pick(t, "amount") is not None,
                }
            )
        if oldest <= cutoff:
            break
        if new_count == 0:
            # Only rows read before: the page held nothing but the instant asked for again. Nothing
            # strictly older means the history is over. Otherwise that instant may hold more rows than
            # a page, or the cursor is stuck: what is missing cannot be told, so fail closed.
            if not await _transactions_page(page, device_id, pocket_id, int(oldest)):
                break
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if oldest >= to:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        if page_number == MAX_TRANSACTION_PAGES - 1:
            raise HTTPException(status_code=502, detail="PORTFOLIO_INCOMPLETE")
        to = int(oldest) + (1 if largest_page > 1 else 0)
    if paged_on_booking_date:
        log.warning("Revolut transactions without createdDate: paged on the booking date")
    return out


def _classify_internal_transfers(accounts: list[dict[str, Any]]) -> None:
    """Classify only transfer legs with a deterministic, cross-pocket mirror."""
    # Keep full legs only for transfers. A card payment with the same id invalidates
    # a mirror even when it appears before either transfer.
    by_transaction_id: dict[str, list[tuple]] = {}
    other_ids = set()
    for account in accounts:
        account_id = account.get("externalId")
        currency = account.get("currency")
        for transaction in account.get("transactions", []):
            transaction_id = transaction.get("externalId")
            source_type = transaction.pop("_sourceType", None)
            if not transaction_id:
                continue
            if source_type != "TRANSFER":
                other_ids.add(transaction_id)
                continue
            by_transaction_id.setdefault(transaction_id, []).append((account_id, currency, transaction))

    for transaction_id, entries in by_transaction_id.items():
        if len(entries) != 2 or transaction_id in other_ids:
            continue
        (account_a, currency_a, transaction_a), (account_b, currency_b, transaction_b) = entries
        amount_a = transaction_a.get("amount")
        amount_b = transaction_b.get("amount")
        if (
            account_a != account_b
            and currency_a == currency_b
            and transaction_a.get("date") == transaction_b.get("date")
            and isinstance(amount_a, (int, float))
            and amount_a != 0
            and isinstance(amount_b, (int, float))
            and amount_a == -amount_b
        ):
            transaction_a["kind"] = "TRANSFER"
            transaction_b["kind"] = "TRANSFER"


def _with_wallet_parents(
    accounts: list[dict[str, Any]], wallet_currencies: dict[str, str], ibans: dict[str, str | None]
) -> list[dict[str, Any]]:
    """Revolut never hands out an account object for the wallet itself -- only its pockets
    and money-boxes -- so without this step every pocket/vault surfaces as its own
    top-level account instead of nesting under one wallet. Synthesizes that missing
    parent (one per entry in `wallet_currencies`) and re-parents same-currency children
    under it. Pure / no I/O so it's unit-testable without a live caller; harvest_accounts
    does the awaiting (each wallet's dominant currency + IBAN) before calling this.

    A child only nests if its currency matches the wallet's dominant currency (Python does
    no FX conversion): a different-currency pocket/vault is re-parented to top-level
    instead of being silently folded in and losing its balance. A parentExternalId that
    doesn't match any known wallet at all (money-boxes report theirs via a looser
    accountId/walletId/podId fallback -- see harvest_accounts) is equally untrusted and
    demoted to top-level, with a warning.

    The parent's balance is set to the sum of its same-currency children's balances --
    REQUIRED because the backend/dashboard excludes children from net-worth and counts
    only the parent (see Account.java)."""
    existing_ids = {a["externalId"] for a in accounts}
    sums: dict[str, float] = dict.fromkeys(wallet_currencies, 0.0)
    incomplete: set[str] = set()
    out: list[dict[str, Any]] = []
    for acc in accounts:
        wallet_id = acc.get("parentExternalId")
        if wallet_id is not None:
            acc = dict(acc)
            if wallet_id not in wallet_currencies:
                log.warning("an account has an unresolvable parent -- keeping it top-level")
                acc["parentExternalId"] = None
            elif acc["currency"] != wallet_currencies[wallet_id]:
                acc["parentExternalId"] = None
            elif acc["balance"] is None:
                incomplete.add(wallet_id)
            else:
                sums[wallet_id] += acc["balance"]
        out.append(acc)
    for wallet_id, ccy in wallet_currencies.items():
        if wallet_id in existing_ids:
            # Revolut sometimes hands a pocket the same id as its own wallet (the pocket
            # loop below already refuses to self-parent it); don't emit a second account
            # under that externalId on top of it.
            log.warning("a wallet shares its externalId with an account -- skipping its synthetic parent")
            continue
        out.append(
            {
                "externalId": wallet_id,
                "name": "Revolut",
                "type": "CHECKING",
                "iban": ibans.get(wallet_id),
                "balance": None if wallet_id in incomplete else sums[wallet_id],
                "currency": ccy,
                "parentExternalId": None,
                "transactions": [],
            }
        )
    return out


async def harvest_accounts(
    page: Caller, device_id: str, on_progress: Callable[[int], None] | None = None
) -> dict[str, Any]:
    accounts: list[dict[str, Any]] = []
    transaction_pocket_ids: dict[str, str] = {}

    # Money-boxes (vaults) first -- record their pocket ids so those pockets are not
    # also surfaced as current accounts (a vault would otherwise appear twice).
    mb_pocket_ids: set = set()
    boxes = await _fetch_money_boxes(page, device_id)
    _check_vault_balance_field(boxes)
    for mb in boxes:
        mb_id = _pick(mb, "id")
        if not mb_id:
            continue
        mb_pocket = _pick(mb, "pocket", default={})
        if isinstance(mb_pocket, dict) and _pick(mb_pocket, "id"):
            mb_pocket_id = _pick(mb_pocket, "id")
            mb_pocket_ids.add(mb_pocket_id)
            transaction_pocket_ids[mb_id] = mb_pocket_id
        bal = mb.get("balance")  # nested {"amount": cents, "currency": "EUR"} or None
        currency = _pick(bal, "currency") if isinstance(bal, dict) else None
        currency = currency or _pick(mb, "currency", "currencyCode", default="EUR")
        balance = _balance(_pick(bal, "amount") if isinstance(bal, dict) else bal, currency, "vault")
        accounts.append(
            {
                "externalId": mb_id,
                "name": _pick(mb, "name", default="Vault"),
                "type": "SAVINGS",
                "iban": None,
                "balance": balance,
                "currency": currency or _pick(mb, "currency", "currencyCode", default="EUR"),
                "parentExternalId": _pick(mb, "accountId", "walletId", "podId"),
                "transactions": [],
            }
        )
    if on_progress:
        on_progress(len(accounts))

    fiat = await _fetch_fiat_currencies(page, device_id)

    # Current-account pockets: keep only real fiat CURRENT pockets; drop closed ones,
    # money-box pockets (dedup), MERCHANT/REVX_FIAT sleeves, and non-fiat (crypto) pockets.
    # `current_ccy` records each wallet's CURRENT-typed pocket currency -- its "home"
    # currency, and the one its IBAN is issued in (see _with_wallet_parents).
    wallets = await _fetch_wallets(page, device_id)
    # The closed and crypto pockets too: they say whether the field still has this name.
    _check_pocket_balance_field([p for _, pockets in wallets for p in pockets])
    current_ccys: dict[str, set] = {}
    for wallet_id, pockets in wallets:
        for pocket in pockets:
            pid = _pick(pocket, "id")
            ptype = _pick(pocket, "type", default="")
            currency = _pick(pocket, "currency", "currencyCode", default="EUR")
            if (
                not pid
                or pocket.get("closed")
                or pid in mb_pocket_ids
                or ptype in NOISE_POCKET_TYPES
                or currency not in fiat
            ):
                continue
            explicit_name = _pick(pocket, "name")
            if explicit_name and str(explicit_name).upper() != "CURRENT":
                pocket_name = explicit_name
            elif str(ptype).upper() == "CURRENT":
                pocket_name = f"Revolut {currency}"
            else:
                pocket_name = ptype or "Revolut"
            accounts.append(
                {
                    "externalId": pid,
                    "name": pocket_name,
                    "type": "CHECKING",
                    "iban": None,
                    "balance": _balance(_pick(pocket, "balance", "amount"), currency, "pocket"),
                    "currency": currency,
                    "parentExternalId": wallet_id if wallet_id and wallet_id != pid else None,
                    "transactions": [],
                }
            )
            transaction_pocket_ids[pid] = pid
            if wallet_id and ptype == "CURRENT":
                current_ccys.setdefault(wallet_id, set()).add(currency)
    if on_progress:
        on_progress(len(accounts))

    # Each wallet's dominant currency: prefer the CURRENT pocket currency with the most
    # sibling accounts (pockets + vaults), breaking ties by highest balance then EUR, so an
    # empty trailing USD pocket never hijacks a primary EUR wallet.
    wallet_ids = {wallet_id for wallet_id, _ in wallets if wallet_id}
    wallet_currencies: dict[str, str] = {}
    for wallet_id in wallet_ids:
        siblings = [a for a in accounts if a["parentExternalId"] == wallet_id]
        counts = Counter(a["currency"] for a in siblings)
        totals: dict[str, float] = {}
        for a in siblings:
            if a["balance"] is not None:
                totals[a["currency"]] = totals.get(a["currency"], 0.0) + (
                    # Keep the tie-break on its former scale: raw yen would outweigh any euro wallet.
                    a["balance"] / 100.0 if a["currency"] in _ZERO_DECIMAL else a["balance"]
                )
        candidates = current_ccys.get(wallet_id) or set(counts.keys())
        if candidates:
            wallet_currencies[wallet_id] = max(
                candidates,
                key=lambda c: (counts.get(c, 0), totals.get(c, 0.0), c == "EUR", c),
            )
        else:
            wallet_currencies[wallet_id] = "EUR"
    ibans: dict[str, str | None] = {}
    for wallet_id, ccy in wallet_currencies.items():
        ibans[wallet_id] = await _fetch_iban(page, device_id, wallet_id, ccy)

    accounts = _with_wallet_parents(accounts, wallet_currencies, ibans)

    for acc in accounts:
        pocket_id = transaction_pocket_ids.get(acc["externalId"])
        if pocket_id:
            acc["transactions"] = await _fetch_transactions(page, device_id, pocket_id, fiat)
            if on_progress:
                on_progress(len(accounts))

    amounts_given = [t.pop("_hasAmount") for acc in accounts for t in acc["transactions"]]
    if amounts_given and not any(amounts_given):
        raise _format_changed("no transaction has an amount")
    if not all(amounts_given):
        log.warning("Revolut transactions without an amount: %d read as 0", amounts_given.count(False))

    _classify_internal_transfers(accounts)
    return {"accounts": accounts}
