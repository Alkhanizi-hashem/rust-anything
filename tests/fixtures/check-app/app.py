"""A tiny app: it calls `member` with objects, not the strings a recording holds."""
import sys

from members import member, shout


class Tag:
    def __init__(self, name):
        self.name = name

    def __eq__(self, other):
        return isinstance(other, Tag) and self.name == other.name

    def __hash__(self):
        return hash(self.name)


if __name__ == "__main__":
    word = sys.argv[1]
    print(shout(word), member(Tag(word), [Tag("a"), Tag("b")]))
