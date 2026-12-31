"""The FastAPI app every sidecar starts from.

It owns the shared-key boundary, /health, the validation envelope and the
request log. A sidecar adds its routes and parsers on top.
"""

import asyncio
import logging
import os
import re
import secrets
import time
from collections.abc import AsyncGenerator, Callable
from contextlib import asynccontextmanager
from http import HTTPStatus
from typing import Any, Protocol

import httpx
from fastapi import FastAPI, HTTPException, Request
from fastapi.exceptions import RequestValidationError, ResponseValidationError
from fastapi.responses import JSONResponse, Response
from pydantic import BaseModel
from starlette.exceptions import HTTPException as StarletteHTTPException
from starlette.middleware.base import RequestResponseEndpoint

from .logs import error_site, safe

log = logging.getLogger("picsou_sidecar")

KEY_ENV = "APP_SIDECAR_API_KEY"
KEY_HEADER = "X-Picsou-Sidecar-Key"
# The backend's SidecarWebClientFactory matches a 401 on this challenge, which is
# how it tells a key mismatch from a bank rejecting the credentials.
CHALLENGE = "Picsou-Sidecar-Key"
HEALTH_PATH = "/health"
_CODE = re.compile(r"[A-Z][A-Z0-9_]*")

ValidationDetail = str | Callable[[Request, RequestValidationError], str]


class HealthResponse(BaseModel):
    status: str
    # Absent outside Docker.
    base: str | None = None


class Background(Protocol):
    """Work that runs for the app's lifetime: a PendingStore, or a module with the same two hooks."""

    async def sweeper(self) -> None: ...

    async def close_all(self) -> None: ...


def sidecar_key() -> str:
    # Trimmed like the backend trims it before sending.
    return os.environ.get(KEY_ENV, "").strip()


def key_matches(supplied: str) -> bool:
    """Whether `supplied` is the sidecar API key, compared in constant time. False when no key is set."""
    expected = sidecar_key()
    # Starlette exposes wire header bytes through Latin-1; recover those bytes so
    # a UTF-8 key with non-ASCII characters compares exactly as configured.
    return bool(expected) and secrets.compare_digest(supplied.encode("latin-1"), expected.encode("utf-8"))


def upstream_unavailable(
    cause: int | httpx.HTTPError, *, has_retry_after: bool | None = None, status_code: int = 502
) -> HTTPException:
    """Preserve the public error while identifying a brief upstream outage.

    A rate limit, a timeout and a dropped connection can all lead to this
    detail. Missing access to the bank's headers must fail closed. Only the
    backend knows whether the operation itself is safe to repeat.
    """
    transient = isinstance(cause, httpx.ConnectError) or (cause in (502, 503, 504) and has_retry_after is False)
    return HTTPException(
        status_code=status_code,
        detail="UPSTREAM_UNAVAILABLE",
        headers={"X-Picsou-Upstream-Transient": "1"} if transient else None,
    )


def otp_field_detail(otp_detail: str = "INVALID_OTP", other: str = "INVALID_DATA") -> ValidationDetail:
    """`otp_detail` when the invalid field is the second-factor `code`, else `other`."""

    def detail(_: Request, exc: RequestValidationError) -> str:
        fields = {str(error["loc"][-1]) for error in exc.errors() if error.get("loc")}
        return otp_detail if "code" in fields else other

    return detail


def create_app(
    *,
    request_log: tuple[logging.Logger, str] | None = None,
    background: Background | None = None,
    validation_detail: ValidationDetail = "INVALID_DATA",
    **fastapi_kwargs: Any,
) -> FastAPI:
    """A FastAPI app behind the shared sidecar key, whose every error is `{"detail": "<CODE>"}`.

    request_log: (logger, label) to log duration and authenticated request paths.
    background: its sweeper runs while the app is up; close_all runs at shutdown.
    validation_detail: answer an invalid body with 400 and this detail, never the
        offending input.
    """

    @asynccontextmanager
    async def lifespan(_: FastAPI) -> AsyncGenerator[None]:
        if not sidecar_key():
            raise RuntimeError(f"{KEY_ENV} must be configured and non-blank")
        if background is None:
            yield
            return
        sweeper = asyncio.create_task(background.sweeper())
        try:
            yield
        finally:
            sweeper.cancel()
            try:
                await sweeper
            except asyncio.CancelledError:
                pass
            await background.close_all()

    app = FastAPI(lifespan=lifespan, **fastapi_kwargs)

    # Before routing, body parsing or any upstream work: /docs, /openapi.json and
    # unknown paths are refused too. The header value is never logged.
    @app.middleware("http")
    async def authenticate_sidecar_request(request: Request, call_next: RequestResponseEndpoint) -> Response:
        request.state.sidecar_authenticated = key_matches(request.headers.get(KEY_HEADER, ""))
        if request.url.path != HEALTH_PATH and not request.state.sidecar_authenticated:
            return JSONResponse(
                status_code=401,
                content={"detail": "UNAUTHORIZED"},
                headers={"WWW-Authenticate": CHALLENGE},
            )
        try:
            return await call_next(request)
        except Exception as exc:  # noqa: BLE001 - the last resort of every route: a code, never the text
            log.error("unexpected failure (%s)", error_site(exc))
            return JSONResponse(status_code=500, content={"detail": "INTERNAL_ERROR"})

    if request_log is not None:
        request_logger, label = request_log

        # Added after the key check, so it wraps it and logs refused calls too.
        @app.middleware("http")
        async def log_request_duration(request: Request, call_next: RequestResponseEndpoint) -> Response:
            started_at = time.monotonic()
            try:
                return await call_next(request)
            finally:
                if request.url.path != HEALTH_PATH and not getattr(request.state, "sidecar_authenticated", False):
                    request_logger.info("%s request refused (duration=%.2fs)", label, time.monotonic() - started_at)
                elif request.url.path != HEALTH_PATH:
                    # Uvicorn percent-decodes the path, so a caller can plant
                    # CR/LF in it and forge log lines.
                    request_logger.info(
                        "%s request completed (path=%s; duration=%.2fs)",
                        label,
                        safe(request.url.path, 200),
                        time.monotonic() - started_at,
                    )

    @app.exception_handler(RequestValidationError)
    async def validation_exception_handler(request: Request, exc: RequestValidationError) -> JSONResponse:
        detail = validation_detail if isinstance(validation_detail, str) else validation_detail(request, exc)
        return JSONResponse(status_code=400, content={"detail": detail})

    @app.exception_handler(ResponseValidationError)
    async def answer_exception_handler(_: Request, exc: ResponseValidationError) -> JSONResponse:
        # Only the paths of the fields: the error itself quotes the member's data.
        fields = {".".join(str(part) for part in error["loc"]) for error in exc.errors()}
        log.error("an answer does not match its model: %s", safe(", ".join(sorted(fields))))
        return JSONResponse(status_code=500, content={"detail": "INTERNAL_ERROR"})

    # FastAPI's own errors (unknown path, wrong method, unreadable body) carry a sentence instead of a code.
    @app.exception_handler(StarletteHTTPException)
    async def http_exception_handler(_: Request, exc: StarletteHTTPException) -> JSONResponse:
        detail = exc.detail if _CODE.fullmatch(exc.detail) else HTTPStatus(exc.status_code).name
        return JSONResponse(status_code=exc.status_code, content={"detail": detail}, headers=exc.headers)

    @app.get(HEALTH_PATH, response_model=HealthResponse, response_model_exclude_unset=True)
    async def health() -> dict[str, str]:
        # The admin instance-status check reads `base` to spot a sidecar still
        # on a pre-base image.
        base = os.environ.get("PICSOU_SIDECAR_BASE")
        return {"status": "ok", "base": base} if base else {"status": "ok"}

    return app
