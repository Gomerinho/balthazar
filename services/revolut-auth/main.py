"""Read-only Revolut sidecar: remote-browser login, then a one-shot harvest.

Login (`/remote/*`, remote.py): the member drives a real Firefox, with no
automation protocol attached, through a VNC view the backend relays. Revolut serves
an hCaptcha to an automated browser (Camoufox, Playwright, #241); a plain Firefox a
person types into passes. Once the profile's session store shows the signed-in app
and `token/info` accepts its cookies, the sidecar reads the accounts over httpx
(harvest.py, session.py) while Firefox is still open, stops it, and keeps the
snapshot in memory. `POST /sync` hands it over once, then answers 401
SESSION_EXPIRED. Credentials, cookies and raw financial responses are never logged.
"""

import asyncio
import re
from pathlib import Path
from typing import Any

from fastapi import HTTPException
from pydantic import BaseModel, ConfigDict, Field

import remote
from picsou_sidecar import configure_logging, create_app
from picsou_sidecar.remote_browser import hardening

log = configure_logging("revolut-auth")

hardening.make_undumpable()
app = create_app(
    request_log=(log, "REVOLUT"),
    background=remote.attempts,
    validation_detail="INVALID_DATA",
)
app.include_router(remote.router)


def _profile_key(member_id: str) -> str:
    return f"member-{member_id}"


class SyncRequest(BaseModel):
    memberId: str


# A label or an id as Revolut sent it: `harvest.py` does not check it is a string, and the backend
# reads a number as its text.
Scalar = str | int | float | bool


class TransactionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: str
    date: str
    description: Scalar
    amount: float = Field(allow_inf_nan=False)
    # Null: the pocket's own.
    currency: str | None
    counterparty: Scalar | None
    # Only on the two legs of a transfer between the member's pockets.
    kind: str | None = None


class AccountPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    externalId: Scalar
    name: Scalar
    type: str
    iban: Scalar | None
    balance: float | None = Field(default=None, allow_inf_nan=False)
    currency: Scalar
    parentExternalId: Scalar | None
    transactions: list[TransactionPayload]


class SnapshotPayload(BaseModel):
    model_config = ConfigDict(extra="forbid")

    accounts: list[AccountPayload]


class ProgressResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")

    phase: str | None
    updatedAt: float | None = None
    accountsFound: int | None = None


class ClearedResponse(BaseModel):
    cleared: bool


@app.post("/sync", response_model=SnapshotPayload, response_model_exclude_unset=True)
async def sync(req: SyncRequest) -> dict[str, Any]:
    """The snapshot the member's remote login harvested, once. Nothing cached: the session is over."""
    snapshot = remote.attempts.take_snapshot(_profile_key(req.memberId))
    if snapshot is None:
        raise HTTPException(401, "SESSION_EXPIRED")
    log.info("Revolut snapshot delivered accounts=%d", len(snapshot.get("accounts", [])))
    return snapshot


@app.get("/progress/{member_id}", response_model=ProgressResponse, response_model_exclude_unset=True)
async def progress(member_id: str) -> dict[str, Any]:
    return remote.attempts.progress(_profile_key(member_id))


@app.delete("/session/{member_id}")
async def forget_profile(member_id: str) -> ClearedResponse:
    """Explicit Forget: ends the member's attempt, drops the snapshot and deletes the profile."""
    # Never normalise an untrusted path component into another member's key.
    if not re.fullmatch(r"[1-9][0-9]*", member_id):
        raise HTTPException(400, "INVALID_DATA")
    key = _profile_key(member_id)
    existed = await asyncio.to_thread(Path(remote.attempts.profile_dir(key)).is_dir)
    try:
        await remote.attempts.forget(key)
    except OSError:
        raise HTTPException(503, "UPSTREAM_UNAVAILABLE") from None
    return ClearedResponse(cleared=existed)
