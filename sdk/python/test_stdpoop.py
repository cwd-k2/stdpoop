"""Tests for stdpoop Python SDK."""

import io
import re
import tempfile

import stdpoop


def test_format_tags():
    assert stdpoop._format_tags({}) == ""
    assert stdpoop._format_tags({"svc": "api"}) == "#[svc=api] "
    # Sorted by key
    result = stdpoop._format_tags({"svc": "api", "lv": "trace"})
    assert result == "#[lv=trace,svc=api] "


def test_escape():
    assert stdpoop._escape("hello") == "hello"
    assert stdpoop._escape("a,b") == "a\\,b"
    assert stdpoop._escape("a]b") == "a\\]b"
    assert stdpoop._escape("a\\b") == "a\\\\b"


def test_write_to_file():
    with tempfile.NamedTemporaryFile(mode="r", suffix=".poop", delete=False) as f:
        path = f.name

    with stdpoop.Writer(path, auto_tags=False) as w:
        w.write("test message", svc="api", lv="info")

    with open(path) as f:
        line = f.read().strip()

    assert line == "#[lv=info,svc=api] test message"


def test_write_with_auto_tags():
    with tempfile.NamedTemporaryFile(mode="r", suffix=".poop", delete=False) as f:
        path = f.name

    with stdpoop.Writer(path, auto_tags=True) as w:
        w.write("hello", svc="test")

    with open(path) as f:
        line = f.read().strip()

    assert "svc=test" in line
    assert "host=" in line
    assert "pid=" in line
    assert "ts=" in line
    assert line.endswith("hello")


def test_write_untagged():
    with tempfile.NamedTemporaryFile(mode="r", suffix=".poop", delete=False) as f:
        path = f.name

    with stdpoop.Writer(path, auto_tags=False) as w:
        w.write("plain message")

    with open(path) as f:
        line = f.read().strip()

    assert line == "plain message"


if __name__ == "__main__":
    test_format_tags()
    test_escape()
    test_write_to_file()
    test_write_with_auto_tags()
    test_write_untagged()
    print("All Python SDK tests passed.")
