package hypereffect

import (
	"encoding/base64"
	"encoding/json"
	"strings"

	"github.com/hypereffect/hypereffect/go/internal/jsonx"
)

// ChunkSize is the most content one `file` message carries, in bytes. Its
// line, in base64, stays well under the 1 MiB that every receiver accepts.
const ChunkSize = 512 * 1024

// FileInfo is a file the user picked, as the renderer writes it in the bound
// signal of a `file` control.
type FileInfo struct {
	// ID is chosen by the renderer, unique within the session. The `file`
	// messages with this id carry the content.
	ID string `json:"id"`
	// Name is the file's name, without any directory.
	Name string `json:"name"`
	// Type is the media type, or "" if the renderer does not know it.
	Type string `json:"type"`
	// Size is the size in bytes.
	Size int64 `json:"size"`
}

// FileInfos returns the files in a bound signal's value, such as
// a.Signal("form.receipt"). Entries that are not file objects are skipped.
func FileInfos(v any) []FileInfo {
	list, _ := v.([]any)
	var out []FileInfo
	for _, f := range list {
		m, ok := f.(map[string]any)
		if !ok {
			continue
		}
		_, hasID := m["id"]
		_, hasName := m["name"]
		_, hasSize := m["size"]
		var info FileInfo
		if !hasID || !hasName || !hasSize || jsonx.Decode(jsonx.MustMarshal(m), &info) != nil ||
			info.Size < 0 {
			continue
		}
		out = append(out, info)
	}
	return out
}

// FileChunk is one `file` message: part of a file's content.
type FileChunk struct {
	ID string
	// Offset is where Data goes in the file. nil means right after the
	// previous chunk with the same id (0 for the first).
	Offset *int64
	Data   []byte
}

// SplitFile splits a file's content into the messages that send it, each
// with at most [ChunkSize] bytes. An empty file is one empty chunk.
func SplitFile(id string, content []byte) []FileChunk {
	var chunks []FileChunk
	for at := 0; at < len(content) || at == 0; at += ChunkSize {
		end := min(at+ChunkSize, len(content))
		offset := int64(at)
		chunks = append(chunks, FileChunk{ID: id, Offset: &offset, Data: content[at:end]})
	}
	return chunks
}

func (c FileChunk) Line() string {
	return encodeLine("file", struct {
		ID     string `json:"id"`
		Offset *int64 `json:"offset,omitempty"`
		Data   string `json:"data"`
	}{c.ID, c.Offset, base64.StdEncoding.EncodeToString(c.Data)})
}

func (FileChunk) rendererMessage() {}

// FileChunkFromMap reads a file message.
func FileChunkFromMap(body map[string]any) (FileChunk, error) {
	id, _ := body["id"].(string)
	if id == "" {
		return FileChunk{}, &ParseError{Kind: ErrInvalid, Detail: "id must be a non-empty string"}
	}
	c := FileChunk{ID: id}
	if o, ok := body["offset"]; ok {
		n, ok := o.(json.Number)
		var i int64
		var err error
		if ok {
			i, err = n.Int64()
		}
		if !ok || err != nil || i < 0 {
			return FileChunk{}, &ParseError{Kind: ErrInvalid, Detail: "offset must be an integer"}
		}
		c.Offset = &i
	}
	s, ok := body["data"].(string)
	var err error
	if ok {
		c.Data, err = DecodeBase64(s)
	}
	if !ok || err != nil {
		return FileChunk{}, &ParseError{Kind: ErrInvalid, Detail: "data must be a base64 string"}
	}
	return c, nil
}

// DecodeBase64 decodes standard base64. Padding is optional; anything else
// outside the alphabet is an error.
func DecodeBase64(s string) ([]byte, error) {
	return base64.RawStdEncoding.DecodeString(strings.TrimRight(s, "="))
}

// Files keeps the content of the files a renderer sent, by id, until the app
// takes it. An app gets the chunks by implementing [FileReceiver].
type Files struct {
	files map[string][]byte
	total int
	limit int
}

// DefaultFilesLimit is the limit of [NewFiles]: 32 MiB in all.
const DefaultFilesLimit = 32 * 1024 * 1024

// NewFiles keeps at most [DefaultFilesLimit] bytes.
func NewFiles() *Files {
	return NewFilesWithLimit(DefaultFilesLimit)
}

// NewFilesWithLimit keeps at most limit bytes of content, over all files.
// Chunks that would go over it are dropped, so their files never complete.
func NewFilesWithLimit(limit int) *Files {
	return &Files{files: map[string][]byte{}, limit: limit}
}

// Receive stores a chunk. It returns false, storing nothing, if the chunk
// would go over the limit or its offset is past the end of what has arrived.
func (f *Files) Receive(c FileChunk) bool {
	buf := f.files[c.ID]
	at := int64(len(buf))
	if c.Offset != nil {
		at = *c.Offset
	}
	if at > int64(len(buf)) {
		return false
	}
	end := int(at) + len(c.Data)
	grows := max(end-len(buf), 0)
	if f.total+grows > f.limit {
		return false
	}
	if end > len(buf) {
		buf = append(buf, make([]byte, end-len(buf))...)
	}
	copy(buf[at:end], c.Data)
	if buf == nil {
		buf = []byte{}
	}
	f.files[c.ID] = buf
	f.total += grows
	return true
}

// Get returns the content of a file, if all of it has arrived.
func (f *Files) Get(info FileInfo) ([]byte, bool) {
	buf, ok := f.files[info.ID]
	if !ok || int64(len(buf)) != info.Size {
		return nil, false
	}
	return buf, true
}

// Take is like Get, and forgets the file.
func (f *Files) Take(info FileInfo) ([]byte, bool) {
	if _, ok := f.Get(info); !ok {
		return nil, false
	}
	return f.Remove(info.ID)
}

// Remove forgets a file, complete or not, and returns what had arrived.
func (f *Files) Remove(id string) ([]byte, bool) {
	buf, ok := f.files[id]
	if !ok {
		return nil, false
	}
	delete(f.files, id)
	f.total -= len(buf)
	return buf, true
}

// Total returns the bytes kept, over all files.
func (f *Files) Total() int {
	return f.total
}
