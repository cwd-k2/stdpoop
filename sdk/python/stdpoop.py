"""
stdpoop — Python SDK for the third standard stream.

Write tagged messages to /dev/stdpoop, a file, or any fd.

    import stdpoop

    poop = stdpoop.Writer()
    poop.write("connection pool acquired", svc="api", lv="trace")

    # Or use fd 3:
    poop = stdpoop.Writer(fd=3)
    poop.write("noisy debug info", req="abc123")

    # Context manager ensures flush/close:
    with stdpoop.Writer("/dev/stdpoop") as poop:
        poop.write("hello", env="prod")
"""

from __future__ import annotations

import os
import sys
from datetime import datetime, timezone


def _escape(value: str) -> str:
    """Escape special characters in tag values."""
    return value.replace("\\", "\\\\").replace(",", "\\,").replace("]", "\\]")


def _format_tags(tags: dict[str, str]) -> str:
    """Format tags as #[k=v,k=v,...] prefix."""
    if not tags:
        return ""
    pairs = ",".join(f"{k}={_escape(str(v))}" for k, v in sorted(tags.items()))
    return f"#[{pairs}] "


class Writer:
    """Write tagged messages to a stdpoop target.

    Args:
        target: File path (default: /dev/stdpoop) or None to use fd.
        fd: File descriptor to write to (overrides target).
        auto_tags: Automatically inject host/pid/ts tags if True.
    """

    def __init__(
        self,
        target: str | None = None,
        fd: int | None = None,
        auto_tags: bool = True,
    ):
        self._auto_tags = auto_tags
        self._host = os.uname().nodename if auto_tags else ""
        self._pid = os.getpid() if auto_tags else 0

        if fd is not None:
            self._file = os.fdopen(os.dup(fd), "w")
            self._owns = True
        elif target:
            self._file = open(target, "a")
            self._owns = True
        else:
            # Default: /dev/stdpoop if it exists, otherwise stderr
            default = "/dev/stdpoop"
            if os.path.exists(default):
                self._file = open(default, "a")
                self._owns = True
            else:
                self._file = sys.stderr
                self._owns = False

    def write(self, message: str, **tags: str) -> None:
        """Write a tagged message.

        Args:
            message: The log payload.
            **tags: Key-value tag pairs (e.g., svc="api", lv="trace").
        """
        if self._auto_tags:
            tags.setdefault("host", self._host)
            tags.setdefault("pid", str(self._pid))
            tags.setdefault("ts", datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z")

        line = f"{_format_tags(tags)}{message}\n"
        self._file.write(line)
        self._file.flush()

    def close(self) -> None:
        if self._owns:
            self._file.close()

    def __enter__(self) -> Writer:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()
