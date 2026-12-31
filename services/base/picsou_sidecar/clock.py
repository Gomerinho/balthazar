"""The date at the bank, not in the container: images run in UTC, a day behind France until 1 or 2 a.m."""

from datetime import date, datetime
from zoneinfo import ZoneInfo

FRANCE = ZoneInfo("Europe/Paris")


def today_in_france() -> date:
    return datetime.now(FRANCE).date()
