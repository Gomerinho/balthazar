"""Plumbing shared by the Picsou bank sidecars. Routes and parsers stay per bank."""

from .app import CHALLENGE, KEY_ENV, KEY_HEADER, create_app, key_matches, otp_field_detail, upstream_unavailable
from .clock import today_in_france
from .logs import SafeFormatter, configure_logging, error_site, safe
from .pending import PendingStore
from .proxy import proxy_from_env

__all__ = [
    "CHALLENGE",
    "KEY_ENV",
    "KEY_HEADER",
    "PendingStore",
    "SafeFormatter",
    "configure_logging",
    "create_app",
    "error_site",
    "key_matches",
    "otp_field_detail",
    "proxy_from_env",
    "safe",
    "today_in_france",
    "upstream_unavailable",
]
