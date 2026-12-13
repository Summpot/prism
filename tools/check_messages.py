"""Fast validation for the desktop catalogs. Rust checks field references at build time."""

import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
PLACEHOLDER = re.compile(r"\{(\w+)\}")


def unique_messages(pairs):
    messages = {}
    for key, value in pairs:
        if not re.fullmatch(r"[a-z_][a-z0-9_]*", key):
            raise ValueError(f"invalid Rust message field {key!r}")
        if key in messages:
            raise ValueError(f"duplicate key {key!r}")
        if not isinstance(value, str):
            raise ValueError(f"expected a string for {key!r}")
        if not value.strip():
            raise ValueError(f"empty message for {key!r}")
        # Translations may reorder named arguments. Keep their multiplicity.
        rest = PLACEHOLDER.sub("", value)
        if "{" in rest or "}" in rest:
            raise ValueError(f"malformed placeholder for {key!r}")
        messages[key] = sorted(PLACEHOLDER.findall(value))
    return messages


def check(root):
    default = "en"
    catalogs = {}
    for path in sorted((root / "messages").glob("*.json")):
        try:
            messages = json.loads(
                path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique_messages
            )
            if not isinstance(messages, dict):
                raise ValueError("expected a message object")
            catalogs[path.stem] = messages
        except ValueError as error:
            yield f"{path.name}: {error}"

    if "zh-CN" not in catalogs:
        yield "missing locale 'zh-CN'"
    if default not in catalogs:
        yield f"missing default locale {default!r}"
        return
    expected = catalogs[default]
    if not expected:
        yield "empty default catalog"
    for locale, actual in catalogs.items():
        for key in sorted(expected.keys() | actual.keys()):
            if key not in actual:
                yield f"{locale}: missing {key!r}"
            elif key not in expected:
                yield f"{locale}: {key!r} is absent from {default}"
            elif expected[key] != actual[key]:
                yield (f"{key}: placeholders differ between {default} "
                       f"{expected[key]} and {locale} {actual[key]}")


if __name__ == "__main__":
    errors = list(check(ROOT))
    if errors:
        sys.exit("\n".join(errors))
    print("Desktop catalog keys and placeholder names agree.")
