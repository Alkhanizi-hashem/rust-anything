"""Membership helpers: the unit that is ported."""


def member(name: str, items: list[str]) -> bool:
    return name in items


def shout(text: str) -> str:
    return text.upper()
