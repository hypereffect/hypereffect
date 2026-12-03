package hypereffect_test

import (
	"bytes"
	"testing"

	he "github.com/hypereffect/hypereffect/go"
)

func TestBase64(t *testing.T) {
	for _, c := range []struct{ raw, enc string }{
		{"", ""}, {"f", "Zg=="}, {"fo", "Zm8="}, {"foo", "Zm9v"},
		{"foob", "Zm9vYg=="}, {"fooba", "Zm9vYmE="}, {"foobar", "Zm9vYmFy"},
	} {
		got, err := he.DecodeBase64(c.enc)
		if err != nil || string(got) != c.raw {
			t.Fatalf("%q: %q %v", c.enc, got, err)
		}
	}
	if got, err := he.DecodeBase64("Zm8"); err != nil || string(got) != "fo" {
		t.Fatalf("unpadded: %q %v", got, err)
	}
	for _, bad := range []string{"Zm9v!", "Z"} {
		if _, err := he.DecodeBase64(bad); err == nil {
			t.Fatalf("%q decoded", bad)
		}
	}
}

func TestSplitAndReassemble(t *testing.T) {
	content := make([]byte, he.ChunkSize*2+7)
	for i := range content {
		content[i] = byte(i)
	}
	chunks := he.SplitFile("f1", content)
	if len(chunks) != 3 {
		t.Fatalf("%d chunks", len(chunks))
	}
	files := he.NewFiles()
	info := he.FileInfo{ID: "f1", Name: "x", Size: int64(len(content))}
	for _, c := range chunks {
		line := c.Line()
		if len(line) >= 1024*1024 {
			t.Fatalf("line of %d bytes", len(line))
		}
		m, err := he.ParseRendererMessage(line[:len(line)-1])
		if err != nil {
			t.Fatal(err)
		}
		if _, ok := files.Get(info); ok {
			t.Fatal("complete too early")
		}
		if !files.Receive(m.(he.FileChunk)) {
			t.Fatal("chunk refused")
		}
	}
	if files.Total() != len(content) {
		t.Fatalf("total %d", files.Total())
	}
	if got, ok := files.Take(info); !ok || !bytes.Equal(got, content) {
		t.Fatal("content differs")
	}
	if files.Total() != 0 {
		t.Fatalf("total %d after take", files.Total())
	}
	want := `file {"id":"f1","offset":0,"data":"aGVsbG8="}` + "\n"
	if got := he.SplitFile("f1", []byte("hello"))[0].Line(); got != want {
		t.Fatalf("got %q", got)
	}
}

func TestOffsetsAndLimits(t *testing.T) {
	files := he.NewFilesWithLimit(6)
	chunk := func(offset int64, data string) he.FileChunk {
		c := he.FileChunk{ID: "a", Data: []byte(data)}
		if offset >= 0 {
			c.Offset = &offset
		}
		return c
	}
	for _, c := range []struct {
		chunk he.FileChunk
		ok    bool
	}{
		{chunk(-1, "abc"), true},
		{chunk(-1, "de"), true},
		{chunk(9, "z"), false}, // a gap
		{chunk(1, "BC"), true}, // a resent part
		{chunk(-1, "fg"), false},
		{chunk(-1, "f"), true},
	} {
		if files.Receive(c.chunk) != c.ok {
			t.Fatalf("%+v: want %v", c.chunk, c.ok)
		}
	}
	if got, _ := files.Remove("a"); string(got) != "aBCdef" {
		t.Fatalf("got %q", got)
	}
	empty := he.SplitFile("e", nil)
	if len(empty) != 1 || !files.Receive(empty[0]) {
		t.Fatal("empty file")
	}
	if got, ok := files.Get(he.FileInfo{ID: "e", Name: "e"}); !ok || len(got) != 0 {
		t.Fatal("empty file incomplete")
	}
}

func TestInvalidFileMessages(t *testing.T) {
	for _, line := range []string{
		`file {"data":"Zm9v"}`,
		`file {"id":"a","data":"Zm9v!"}`,
		`file {"id":"a","offset":-1,"data":""}`,
		`file {"id":"a","offset":1.5,"data":""}`,
	} {
		if _, err := he.ParseRendererMessage(line); err == nil {
			t.Fatalf("%s parsed", line)
		}
	}
	m, err := he.ParseRendererMessage(`file {"id":"a","data":"Zm9v"}`)
	if err != nil || m.(he.FileChunk).Offset != nil {
		t.Fatalf("%+v %v", m, err)
	}
}

func TestFileInfos(t *testing.T) {
	v := []any{
		map[string]any{"id": "f1", "name": "a.txt", "type": "text/plain", "size": 5},
		map[string]any{"id": "f2", "name": "b", "size": 0},
		map[string]any{"id": "f3", "size": 1},
		"nope",
	}
	got := he.FileInfos(v)
	want := []he.FileInfo{{"f1", "a.txt", "text/plain", 5}, {"f2", "b", "", 0}}
	if len(got) != len(want) || got[0] != want[0] || got[1] != want[1] {
		t.Fatalf("got %+v", got)
	}
}
