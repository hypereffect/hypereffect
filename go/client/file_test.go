package client_test

import (
	"bytes"
	"reflect"
	"testing"

	he "github.com/hypereffect/hypereffect/go"
	"github.com/hypereffect/hypereffect/go/client"
	"github.com/hypereffect/hypereffect/go/ui"
)

type received struct {
	name string
	data []byte
}

type upload struct {
	files    *he.Files
	received []received
}

func newUpload() *upload { return &upload{files: he.NewFiles()} }

func (u *upload) Files() *he.Files { return u.files }

func (u *upload) Hello(out *he.Outbox, _ he.Hello) {
	out.Element(ui.File("doc").Label("Document").Accept(".txt,text/plain").
		Multiple(he.Cel("s.many")).Bind("form.doc").OnChange(he.Do("upload")))
	out.Element(ui.File("nobind").OnChange(he.Do("upload")))
	out.Signal(map[string]any{"many": true})
}

func (u *upload) Action(out *he.Outbox, a *he.Action) {
	v, _ := a.Signal("form.doc")
	for _, info := range he.FileInfos(v) {
		data, ok := u.files.Take(info)
		if !ok {
			panic("the content arrives first")
		}
		u.received = append(u.received, received{info.Name, data})
	}
	out.Signal(map[string]any{"form": map[string]any{"doc": []any{}}})
}

func picked(name string, data []byte) client.PickedFile {
	return client.PickedFile{Name: name, Type: "text/plain", Data: data}
}

func TestPickedFilesReachTheApp(t *testing.T) {
	l := client.NewLoopback(newUpload)
	big := make([]byte, he.ChunkSize+10)
	for i := range big {
		big[i] = byte(i)
	}
	if !l.PickFiles("doc", []client.PickedFile{picked("a.txt", []byte("hello")), picked("b.bin", big)}) {
		t.Fatal("nothing sent")
	}
	app, _ := l.Server.App()
	want := []received{{"a.txt", []byte("hello")}, {"b.bin", big}}
	if len(app.received) != 2 {
		t.Fatalf("received %d files", len(app.received))
	}
	for i, r := range app.received {
		if r.name != want[i].name || !bytes.Equal(r.data, want[i].data) {
			t.Fatalf("file %d: %s", i, r.name)
		}
	}
	if app.files.Total() != 0 {
		t.Fatalf("total %d", app.files.Total())
	}
	if v, _ := l.Client.Value("form.doc"); !reflect.DeepEqual(v, []any{}) {
		t.Fatalf("form.doc = %v", v)
	}
	if d := l.Client.TakeDiagnostics(); len(d) != 0 {
		t.Fatal(d)
	}
}

func TestTheBoundSignalDescribesTheFiles(t *testing.T) {
	l := client.NewLoopback(newUpload)
	l.Write("many", false)
	lines := l.Client.PickFiles("doc", []client.PickedFile{picked("a.txt", []byte("hi")), picked("b.txt", nil)})
	// Only the first file without `multiple`, then the action.
	want := []string{
		`file {"id":"f1","offset":0,"data":"aGk="}` + "\n",
		`action {"name":"upload","signals":{"form":{"doc":[{"id":"f1","name":"a.txt","size":2,"type":"text/plain"}]},"many":false}}` + "\n",
	}
	if !reflect.DeepEqual(lines, want) {
		t.Fatalf("got %q", lines)
	}
	if v, _ := l.Client.Attr("doc", "accept"); v != ".txt,text/plain" {
		t.Fatalf("accept = %v", v)
	}
}

func TestNothingIsSentFromADisabledControlOrAnotherComponent(t *testing.T) {
	l := client.NewLoopback(newUpload)
	l.Server.Output().Element(ui.File("doc").Disabled(true).Bind("form.doc"))
	l.Server.Output().Element(ui.Input("text").Bind("t"))
	l.Pump()
	for _, id := range []string{"doc", "text", "missing"} {
		if l.PickFiles(id, []client.PickedFile{picked("a", []byte{1})}) {
			t.Fatalf("%s sent", id)
		}
	}
	if _, ok := l.Client.Value("form.doc"); ok {
		t.Fatal("form.doc written")
	}
}

func TestContentIsSentWithoutBind(t *testing.T) {
	l := client.NewLoopback(newUpload)
	// Without `bind` the content is still sent, but no action can name it.
	lines := l.Client.PickFiles("nobind", []client.PickedFile{picked("a", []byte{1, 2})})
	if len(lines) != 2 || lines[0][:5] != "file " {
		t.Fatalf("got %q", lines)
	}
}
