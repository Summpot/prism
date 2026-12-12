"""Check the locale files and Avalonia indexer bindings without building the GUI."""

import json
from pathlib import Path
import re
import sys
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
PLACEHOLDER = re.compile(r"\{(\w+)\}")
BINDING = re.compile(r"(?:\{Binding\s+|\bPath\s*=\s*)\[([^\]]+)\]")
INDEXER = re.compile(r"\[([^\]]+)\]")


def locale_bindings(element):
    """Yield a catalog key and the arguments its caller actually supplies."""
    for value in element.attrib.values():
        if "LocalizationManager.Instance" in value:
            for key in BINDING.findall(value):
                yield key, []

    for child in element:
        if child.tag.rsplit("}", 1)[-1] != "Binding":
            continue
        if "LocalizationManager.Instance" not in child.get("Source", ""):
            continue
        match = INDEXER.fullmatch(child.get("Path", "").strip())
        if not match:
            continue
        key = match[1]
        # GetString returns the key for parameterized messages. This specific
        # multi-binding invokes Messages.MiddlewareDefault with the first value.
        typed = (
            key == "middleware_default"
            and element.tag.rsplit("}", 1)[-1] == "MultiBinding"
            and element.get("Converter", "").endswith(":Converters.MiddlewareDefaultLabel}")
            and len(element) >= 2 and element[1] is child
        )
        yield key, ["value"] if typed else []


def unique_messages(pairs):
    messages = {}
    for key, value in pairs:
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
    project = ElementTree.parse(root / "src/Prism.csproj")
    default = project.findtext(".//ZeroI18nDefaultLocale")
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

    if default not in catalogs:
        yield f"missing default locale {default!r}"
        return
    expected = catalogs[default]
    for locale, actual in catalogs.items():
        for key in sorted(expected.keys() | actual.keys()):
            if key not in actual:
                yield f"{locale}: missing {key!r}"
            elif key not in expected:
                yield f"{locale}: {key!r} is absent from {default}"
            elif expected[key] != actual[key]:
                yield (f"{key}: placeholders differ between {default} "
                       f"{expected[key]} and {locale} {actual[key]}")

    for path in sorted((root / "src").rglob("*.axaml")):
        if {"bin", "obj"}.intersection(path.relative_to(root).parts):
            continue
        for element in ElementTree.parse(path).iter():
            if element.get("Command") == "{Binding SelectLocaleCommand}":
                locale = element.get("CommandParameter")
                if locale not in catalogs:
                    yield f"{path.name}: missing locale {locale!r}"
            for key, arguments in locale_bindings(element):
                if key not in expected:
                    yield f"{path.relative_to(root)}: unknown locale key {key!r}"
                elif expected[key] != arguments:
                    yield (f"{path.relative_to(root)}: {key!r} requires parameters "
                           f"{expected[key]}, binding provides {arguments}")


if __name__ == "__main__":
    errors = list(check(ROOT))
    if errors:
        sys.exit("\n".join(errors))
    print("Locale keys, placeholders and Avalonia bindings agree.")
