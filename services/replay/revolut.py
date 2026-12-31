"""Deterministic replay cases for `services/revolut-auth/harvest.py` via `Caller`."""

import json
from datetime import UTC, datetime, timedelta
from typing import Any

from fastapi import HTTPException

from .common import CASSETTES_DIR, SERVICES_DIR, ReplayCase, ReplayOutcome, load_module

_CASSETTES = CASSETTES_DIR / "revolut"


def _harvest() -> Any:
    return load_module(
        "picsou_replay_revolut_harvest",
        SERVICES_DIR / "revolut-auth" / "harvest.py",
    )


class CassetteCaller:
    """Revolut `Caller` implementation backed by an anonymized JSON cassette."""

    def __init__(self, cassette: dict[str, Any]) -> None:
        self._cassette = cassette
        self._anchor = datetime.now(UTC).replace(hour=12, minute=0, second=0, microsecond=0)

    def _materialize_transactions(self, pocket_id: str, to_ms: int) -> list[dict[str, Any]]:
        rows: list[dict[str, Any]] = []
        for item in self._cassette.get("transactions", {}).get(pocket_id, []):
            row = dict(item)
            days_ago = row.pop("daysAgo", None)
            if days_ago is not None:
                ts_ms = int((self._anchor - timedelta(days=int(days_ago))).timestamp() * 1000)
                row.setdefault("createdDate", ts_ms)
                row.setdefault("completedDate", ts_ms)
            created = row.get("createdDate", row.get("completedDate", 0))
            if isinstance(created, (int, float)) and created < to_ms:
                rows.append(row)
        rows.sort(key=lambda r: r.get("createdDate", 0), reverse=True)
        return rows

    async def call(
        self,
        path: str,
        device_id: str,  # noqa: ARG002 - required by harvest.Caller protocol
        method: str = "GET",  # noqa: ARG002 - required by harvest.Caller protocol
        params: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        params = params or {}
        if path == "/api/retail/user/current/money-boxes":
            if params.get("accountType") in ("PERSONAL", None):
                return {"status": 200, "data": self._cassette.get("moneyBoxes", [])}
            return {"status": 200, "data": []}
        if path == "/api/retail/currencies":
            return {"status": 200, "data": self._cassette.get("currencies", [])}
        if path == "/api/retail/wallets":
            return {"status": 200, "data": self._cassette.get("wallets", {})}
        if path == "/api/retail/bank-accounts/account-details":
            key = f"{params.get('walletId', '')}:{params.get('currency', '')}"
            details = self._cassette.get("accountDetails", {}).get(key)
            return {"status": 200, "data": details} if details is not None else {"status": 404, "data": None}
        if path == "/api/retail/user/current/transactions/last":
            pocket_id = str(params.get("internalPocketId", ""))
            to_ms = int(params.get("to", 0))
            return {"status": 200, "data": self._materialize_transactions(pocket_id, to_ms)}
        return {"status": 404, "data": None}


async def _replay_multi_currency_happy() -> ReplayOutcome:
    harvest = _harvest()
    cassette = json.loads((_CASSETTES / "multi_currency_happy.json").read_text(encoding="utf-8"))
    caller = CassetteCaller(cassette)
    result = await harvest.harvest_accounts(caller, cassette["deviceId"])
    accounts = result["accounts"]
    by_id = {acc["externalId"]: acc for acc in accounts}

    eur_tx = {tx["externalId"]: tx for tx in by_id["pkt-eur-001"]["transactions"]}
    mb_tx = {tx["externalId"]: tx for tx in by_id["mb-eur-001"]["transactions"]}
    jpy_tx = {tx["externalId"]: tx for tx in by_id["pkt-jpy-001"]["transactions"]}

    excluded_noise = all(
        noise_id not in by_id for noise_id in ("pkt-noise-merchant", "pkt-noise-revx", "pkt-closed", "pkt-crypto")
    )
    ok = (
        len(accounts) == 5
        and excluded_noise
        and by_id["wal-001"]["balance"] == 3734.56
        and by_id["wal-001"]["iban"] == "FR0000000000000000000000000"
        and by_id["pkt-eur-001"]["parentExternalId"] == "wal-001"
        and by_id["mb-eur-001"]["parentExternalId"] == "wal-001"
        and by_id["pkt-usd-001"]["parentExternalId"] is None
        and by_id["pkt-usd-001"]["balance"] == 500.25
        and by_id["pkt-jpy-001"]["parentExternalId"] is None
        and by_id["pkt-jpy-001"]["balance"] == 15000.0
        and eur_tx["tx-eur-fee"]["amount"] == -9.99
        and eur_tx["tx-xfer-001"].get("kind") == "TRANSFER"
        and mb_tx["tx-xfer-001"].get("kind") == "TRANSFER"
        and jpy_tx["tx-jpy-001"]["amount"] == -1200.0
    )
    return ReplayOutcome(
        provider="revolut",
        cassette="multi_currency_happy",
        kind="happy",
        ok=ok,
        summary={
            "accountIds": sorted(by_id),
            "walletEurBalance": by_id["wal-001"]["balance"],
            "jpyBalance": by_id["pkt-jpy-001"]["balance"],
            "jpyTxAmount": jpy_tx["tx-jpy-001"]["amount"],
            "noiseFiltered": excluded_noise,
        },
        error=None if ok else "unexpected Revolut multi-currency harvest result",
    )


async def _replay_invalid_balance() -> ReplayOutcome:
    harvest = _harvest()
    cassette = json.loads((_CASSETTES / "error_invalid_balance.json").read_text(encoding="utf-8"))
    caller = CassetteCaller(cassette)
    try:
        await harvest.harvest_accounts(caller, cassette["deviceId"])
    except HTTPException as exc:
        ok = exc.status_code == 502 and exc.detail == "INVALID_DATA"
        return ReplayOutcome(
            provider="revolut",
            cassette="error_invalid_balance",
            kind="error",
            ok=ok,
            summary={"status": exc.status_code, "errorCode": exc.detail},
            error=None if ok else f"unexpected HTTPException({exc.status_code}, {exc.detail})",
        )
    return ReplayOutcome(
        provider="revolut",
        cassette="error_invalid_balance",
        kind="error",
        ok=False,
        error="expected HTTPException(502, INVALID_DATA) on invalid balance",
    )


def cases() -> list[ReplayCase]:
    return [
        ReplayCase("revolut", "multi_currency_happy", "happy", _replay_multi_currency_happy),
        ReplayCase("revolut", "error_invalid_balance", "error", _replay_invalid_balance),
    ]
