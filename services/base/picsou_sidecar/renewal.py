"""Keep a verified cookie rotation separate from a later collection error."""

from typing import Literal, cast, get_args

from fastapi import HTTPException
from pydantic import BaseModel, ConfigDict, Field

CollectionError = Literal[
    "UPSTREAM_UNAVAILABLE",
    "UPSTREAM_FORMAT_CHANGED",
    "PORTFOLIO_INCOMPLETE",
    "RATE_LIMITED",
    "INVALID_DATA",
    "INTERNAL_ERROR",
]


class RenewalOnly(BaseModel):
    """No accounts or plans. An empty list could close the member's accounts."""

    model_config = ConfigDict(extra="forbid")
    sessionState: str = Field(repr=False)
    collectionError: CollectionError


def renewal_or_raise(state: str | None, error: HTTPException) -> RenewalOnly:
    if state is None or error.detail not in get_args(CollectionError) or error.status_code in (401, 403):
        raise error
    return RenewalOnly(sessionState=state, collectionError=cast("CollectionError", error.detail))
