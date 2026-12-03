"""Files the user picks in a ``file`` control: the objects the renderer
writes in the bound signal, the ``file`` messages that carry the content, and
:class:`Files`, which puts the content back together on the server.

::

    files = Files()
    for chunk in FileChunk.split("f1", b"hello"):
        files.receive(chunk)
    info = file_infos([{"id": "f1", "name": "a.txt", "type": "text/plain", "size": 5}])[0]
    assert files.take(info) == b"hello"
"""

from __future__ import annotations

import base64
import binascii
import re
from dataclasses import dataclass

from .message import Json, ParseError, ParseErrorKind, encode_line

CHUNK_SIZE = 512 * 1024
"""The most content one ``file`` message carries, in bytes. Its line, in
base64, stays well under the 1 MiB that every receiver accepts."""


@dataclass(frozen=True)
class FileInfo:
    """A file the user picked, as the renderer writes it in the bound
    signal."""

    id: str
    """Chosen by the renderer, unique within the session. The ``file``
    messages with this id carry the content."""
    name: str
    """The file's name, without any directory."""
    type: str
    """The media type, or ``""`` if the renderer does not know it."""
    size: int
    """The size in bytes."""

    def to_json(self) -> dict[str, Json]:
        return {"id": self.id, "name": self.name, "type": self.type, "size": self.size}


def file_infos(v: Json) -> list[FileInfo]:
    """The files in a bound signal's value, such as
    ``action.signal("form.receipt")``. Entries that are not file objects are
    skipped."""
    out = []
    for f in v if isinstance(v, list) else []:
        if not isinstance(f, dict):
            continue
        id, name, type, size = f.get("id"), f.get("name"), f.get("type", ""), f.get("size")
        if not (isinstance(id, str) and isinstance(name, str) and isinstance(type, str)):
            continue
        if not isinstance(size, int) or isinstance(size, bool) or size < 0:
            continue
        out.append(FileInfo(id, name, type, size))
    return out


@dataclass(frozen=True)
class FileChunk:
    """One ``file`` message: part of a file's content."""

    id: str
    offset: int | None
    """Where ``data`` goes in the file. None means right after the previous
    chunk with the same id (0 for the first)."""
    data: bytes

    @staticmethod
    def split(id: str, content: bytes) -> list[FileChunk]:
        """Splits a file's content into the messages that send it, each with
        at most :data:`CHUNK_SIZE` bytes. An empty file is one empty chunk."""
        starts = range(0, len(content), CHUNK_SIZE) if content else [0]
        return [FileChunk(id, at, content[at:at + CHUNK_SIZE]) for at in starts]

    @staticmethod
    def from_json(body: dict[str, Json]) -> FileChunk:
        """Reads a file message's object. Raises ParseError."""
        id, offset, data = body.get("id"), body.get("offset"), body.get("data")
        if not isinstance(id, str) or not id:
            raise ParseError(ParseErrorKind.INVALID, "id must be a non-empty string")
        if "offset" in body and (not isinstance(offset, int) or isinstance(offset, bool) or offset < 0):
            raise ParseError(ParseErrorKind.INVALID, "offset must be an integer")
        content = decode_base64(data) if isinstance(data, str) else None
        if content is None:
            raise ParseError(ParseErrorKind.INVALID, "data must be a base64 string")
        return FileChunk(id, offset if isinstance(offset, int) else None, content)

    def to_json(self) -> dict[str, Json]:
        o: dict[str, Json] = {"id": self.id}
        if self.offset is not None:
            o["offset"] = self.offset
        o["data"] = base64.b64encode(self.data).decode("ascii")
        return o

    def to_line(self) -> str:
        return encode_line("file", self.to_json())


class Files:
    """The content of the files a renderer sent, kept by id until the app
    takes it. An app gets the chunks by setting :attr:`App.files
    <hypereffect.App.files>`.

    Keeps at most ``limit`` bytes of content, over all files. Chunks that
    would go over it are dropped, so their files never complete."""

    DEFAULT_LIMIT = 32 * 1024 * 1024
    """The default limit: 32 MiB in all."""

    def __init__(self, limit: int = DEFAULT_LIMIT) -> None:
        self._files: dict[str, bytearray] = {}
        self._total = 0
        self._limit = limit

    def receive(self, chunk: FileChunk) -> bool:
        """Stores a chunk. Returns False, storing nothing, if it would go over
        the limit or its offset is past the end of what has arrived."""
        buf = self._files.get(chunk.id, bytearray())
        at = len(buf) if chunk.offset is None else chunk.offset
        if at > len(buf):
            return False
        end = at + len(chunk.data)
        grows = max(end - len(buf), 0)
        if self._total + grows > self._limit:
            return False
        buf[at:end] = chunk.data
        self._files[chunk.id] = buf
        self._total += grows
        return True

    def get(self, info: FileInfo) -> bytes | None:
        """The content of a file, if all of it has arrived."""
        buf = self._files.get(info.id)
        return bytes(buf) if buf is not None and len(buf) == info.size else None

    def take(self, info: FileInfo) -> bytes | None:
        """Like :meth:`get`, and forgets the file."""
        if self.get(info) is None:
            return None
        return self.remove(info.id)

    def remove(self, id: str) -> bytes | None:
        """Forgets a file, complete or not, and returns what had arrived."""
        buf = self._files.pop(id, None)
        if buf is None:
            return None
        self._total -= len(buf)
        return bytes(buf)

    @property
    def total(self) -> int:
        """The bytes kept, over all files."""
        return self._total


_BASE64 = re.compile(r"[A-Za-z0-9+/]*={0,2}")


def decode_base64(s: str) -> bytes | None:
    """Decodes standard base64. Padding is optional; anything else outside
    the alphabet gives None."""
    if not _BASE64.fullmatch(s):
        return None
    s = s.rstrip("=")
    if len(s) % 4 == 1:
        return None
    try:
        return base64.b64decode(s + "=" * (-len(s) % 4), validate=True)
    except binascii.Error:
        return None


__all__ = ["CHUNK_SIZE", "FileChunk", "FileInfo", "Files", "decode_base64", "file_infos"]
