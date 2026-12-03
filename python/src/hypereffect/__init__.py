"""Types and helpers for `hypereffect <https://hypereffect.dev>`_, a small
hypermedia protocol for server-driven UI.

- Elements, handlers, server and renderer messages, and the line framing.
  Building an interface looks like
  ``ui.text("title").parent("main").variant("h1").text("Inbox")``.
- :mod:`hypereffect.signals`: merge patch, local signals and signal paths.
- The components, their attributes and nesting rules.
- :mod:`hypereffect.file`: files picked in a ``file`` control, and putting
  their content back together on the server.
- An :class:`App` base class for per-session logic, and a :class:`Server`
  that drives one from any transport.
- :mod:`hypereffect.client`: the renderer side without drawing, and a
  ``Loopback`` that connects it to a Server for tests.
"""

from . import signals, ui
from .components import Attr, AttrType, Component, accepts
from .file import CHUNK_SIZE, FileChunk, FileInfo, Files, file_infos
from .message import (
    Action,
    Close,
    Element,
    Handler,
    Hello,
    Json,
    LineBuffer,
    Log,
    LogType,
    Metadata,
    ParseError,
    ParseErrorKind,
    RendererMessage,
    Remove,
    ServerMessage,
    Signal,
    cel,
    encode_line,
    is_cel,
    parse_line,
    parse_renderer_message,
    parse_server_message,
)
from .server import App, Outbox, Server

__all__ = [
    "Action", "App", "Attr", "AttrType", "CHUNK_SIZE", "Close", "Component", "Element", "FileChunk", "FileInfo",
    "Files", "Handler", "Hello", "Json",
    "LineBuffer", "Log", "LogType", "Metadata", "Outbox", "ParseError", "ParseErrorKind",
    "RendererMessage",
    "Remove", "Server", "ServerMessage", "Signal", "accepts", "cel", "encode_line", "file_infos", "is_cel",
    "parse_line", "parse_renderer_message", "parse_server_message", "signals", "ui",
]
