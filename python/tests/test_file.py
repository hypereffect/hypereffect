import pytest

from hypereffect import (
    CHUNK_SIZE, Action, App, FileChunk, FileInfo, Files, Handler, Json, Outbox, ParseError, cel, file_infos,
    parse_renderer_message, ui,
)
from hypereffect.client import Loopback, PickedFile
from hypereffect.file import decode_base64


def test_base64() -> None:
    for raw, enc in [(b"", ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg=="),
                     (b"fooba", "Zm9vYmE="), (b"foobar", "Zm9vYmFy")]:
        assert decode_base64(enc) == raw
        assert FileChunk("a", None, raw).to_json()["data"] == enc
    assert decode_base64("Zm8") == b"fo"
    assert decode_base64("Zm9v!") is None
    assert decode_base64("Zm 9v") is None
    assert decode_base64("Z") is None


def test_split_and_reassemble() -> None:
    content = bytes(i % 256 for i in range(CHUNK_SIZE * 2 + 7))
    chunks = FileChunk.split("f1", content)
    assert len(chunks) == 3
    files = Files()
    info = FileInfo("f1", "x", "", len(content))
    for c in chunks:
        line = c.to_line()
        assert len(line) < 1024 * 1024
        m = parse_renderer_message(line.rstrip("\n"))
        assert isinstance(m, FileChunk)
        assert files.get(info) is None
        assert files.receive(m)
    assert files.total == len(content)
    assert files.take(info) == content
    assert files.total == 0
    assert FileChunk.split("f1", b"hello")[0].to_line() == 'file {"id":"f1","offset":0,"data":"aGVsbG8="}\n'


def test_offsets_and_limits() -> None:
    files = Files(6)
    assert files.receive(FileChunk("a", None, b"abc"))
    assert files.receive(FileChunk("a", None, b"de"))
    assert not files.receive(FileChunk("a", 9, b"z")), "a gap"
    assert files.receive(FileChunk("a", 1, b"BC")), "a resent part"
    assert not files.receive(FileChunk("a", None, b"fg")), "over the limit"
    assert files.receive(FileChunk("a", None, b"f"))
    assert files.remove("a") == b"aBCdef"
    empty = FileChunk.split("e", b"")
    assert len(empty) == 1
    assert files.receive(empty[0])
    assert files.get(FileInfo("e", "e", "", 0)) == b""


@pytest.mark.parametrize("body", [
    '{"data":"Zm9v"}', '{"id":"a","data":"Zm9v!"}', '{"id":"a","offset":-1,"data":""}',
    '{"id":"a","offset":1.5,"data":""}', '{"id":"a"}',
])
def test_invalid_file_messages(body: str) -> None:
    with pytest.raises(ParseError):
        parse_renderer_message(f"file {body}")


def test_offset_is_optional() -> None:
    m = parse_renderer_message('file {"id":"a","data":"Zm9v"}')
    assert m == FileChunk("a", None, b"foo")


def test_file_infos() -> None:
    assert file_infos([
        {"id": "f1", "name": "a.txt", "type": "text/plain", "size": 5},
        {"id": "f2", "name": "b", "size": 0},
        {"id": "f3", "size": 1},
        "nope",
    ]) == [FileInfo("f1", "a.txt", "text/plain", 5), FileInfo("f2", "b", "", 0)]
    assert file_infos(None) == []


class Upload(App):
    def __init__(self) -> None:
        self.files = Files()
        self.received: list[tuple[str, bytes]] = []

    def hello(self, out: Outbox, hello: dict[str, Json]) -> None:
        out.element(ui.file("doc").label("Document").accept(".txt,text/plain").multiple(cel("s.many"))
                    .bind("form.doc").on_change(Handler(action="upload")))
        out.element(ui.file("nobind").on_change(Handler(action="upload")))
        out.signal({"many": True})

    def action(self, out: Outbox, action: Action) -> None:
        for info in file_infos(action.signal("form.doc")):
            data = self.files.take(info)
            assert data is not None, "the content arrives first"
            self.received.append((info.name, data))
        out.signal({"form": {"doc": []}})


def picked(name: str, data: bytes) -> PickedFile:
    return PickedFile(name, "text/plain", data)


def test_picked_files_reach_the_app() -> None:
    l = Loopback(Upload)
    big = bytes(i % 256 for i in range(CHUNK_SIZE + 10))
    assert l.pick_files("doc", [picked("a.txt", b"hello"), picked("b.bin", big)])
    app = l.server.app
    assert app is not None
    assert app.received == [("a.txt", b"hello"), ("b.bin", big)]
    assert app.files.total == 0
    assert l.client.value("form.doc") == []
    assert l.client.take_diagnostics() == []


def test_the_bound_signal_describes_the_files() -> None:
    l = Loopback(Upload)
    l.write("many", False)
    lines = l.client.pick_files("doc", [picked("a.txt", b"hi"), picked("b.txt", b"")])
    # Only the first file without `multiple`, then the action.
    assert lines == [
        'file {"id":"f1","offset":0,"data":"aGk="}\n',
        'action {"name":"upload","signals":{"many":false,"form":{"doc":[{"id":"f1","name":"a.txt",'
        '"type":"text/plain","size":2}]}}}\n',
    ]
    assert l.client.attr("doc", "accept") == ".txt,text/plain"


def test_nothing_is_sent_from_a_disabled_control_or_another_component() -> None:
    l = Loopback(Upload)
    l.server.output.element(ui.file("doc").disabled(True).bind("form.doc"))
    l.server.output.element(ui.input("text").bind("t"))
    l.pump()
    for id in ["doc", "text", "missing"]:
        assert not l.pick_files(id, [picked("a", b"\x01")])
    assert l.client.value("form.doc") is None


def test_the_content_is_sent_without_bind() -> None:
    l = Loopback(Upload)
    # Without `bind` the content is still sent, but no action can name it.
    lines = l.client.pick_files("nobind", [picked("a", b"\x01\x02")])
    assert len(lines) == 2
    assert lines[0].startswith("file ")
