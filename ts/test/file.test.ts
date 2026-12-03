import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  type Action, type App, CHUNK_SIZE, cel, decodeBase64, encodeBase64, FileChunk, fileInfos, Files, Handler,
  type JsonObject, type Outbox, parseRendererMessage, ui,
} from '../src/index.ts';
import { Loopback, type PickedFile, Session } from '../src/client.ts';

const bytes = (s: string) => new TextEncoder().encode(s);

test('base64 round trips', () => {
  for (const [raw, enc] of [
    ['', ''], ['f', 'Zg=='], ['fo', 'Zm8='], ['foo', 'Zm9v'], ['foob', 'Zm9vYg=='], ['fooba', 'Zm9vYmE='],
    ['foobar', 'Zm9vYmFy'],
  ] as const) {
    assert.equal(encodeBase64(bytes(raw)), enc);
    assert.deepEqual(decodeBase64(enc), bytes(raw));
  }
  const all = Uint8Array.from({ length: 256 }, (_, i) => i);
  assert.deepEqual(decodeBase64(encodeBase64(all)), all);
  assert.deepEqual(decodeBase64('Zm8'), bytes('fo'));
  assert.equal(decodeBase64('Zm9v!'), undefined);
  assert.equal(decodeBase64('Zm 9v'), undefined);
  assert.equal(decodeBase64('Z'), undefined);
});

test('split and reassemble', () => {
  const content = Uint8Array.from({ length: CHUNK_SIZE * 2 + 7 }, (_, i) => i);
  const chunks = FileChunk.split('f1', content);
  assert.equal(chunks.length, 3);
  const files = new Files();
  const info = { id: 'f1', name: 'x', type: '', size: content.length };
  for (const c of chunks) {
    const line = c.toLine();
    assert.ok(line.length < 1024 * 1024);
    const m = parseRendererMessage(line.trimEnd());
    assert.equal(m.tag, 'file');
    assert.equal(files.get(info), undefined);
    assert.ok(files.receive((m as { chunk: FileChunk }).chunk));
  }
  assert.equal(files.total, content.length);
  assert.deepEqual(files.take(info), content);
  assert.equal(files.total, 0);
  assert.equal(
    FileChunk.split('f1', bytes('hello'))[0]!.toLine(),
    'file {"id":"f1","offset":0,"data":"aGVsbG8="}\n',
  );
});

test('offsets and limits', () => {
  const files = new Files(6);
  const chunk = (offset: number | undefined, data: string) => new FileChunk('a', offset, bytes(data));
  assert.ok(files.receive(chunk(undefined, 'abc')));
  assert.ok(files.receive(chunk(undefined, 'de')));
  assert.ok(!files.receive(chunk(9, 'z')), 'a gap');
  assert.ok(files.receive(chunk(1, 'BC')), 'a resent part');
  assert.ok(!files.receive(chunk(undefined, 'fg')), 'over the limit');
  assert.ok(files.receive(chunk(undefined, 'f')));
  assert.deepEqual(files.remove('a'), bytes('aBCdef'));
  const empty = FileChunk.split('e', new Uint8Array(0));
  assert.equal(empty.length, 1);
  assert.ok(files.receive(empty[0]!));
  assert.deepEqual(files.get({ id: 'e', name: 'e', type: '', size: 0 }), new Uint8Array(0));
});

test('invalid file messages', () => {
  for (const body of [
    '{"data":"Zm9v"}', '{"id":"a","data":"Zm9v!"}', '{"id":"a","offset":-1,"data":""}',
    '{"id":"a","offset":1.5,"data":""}', '{"id":"a"}',
  ]) {
    assert.throws(() => parseRendererMessage(`file ${body}`), body);
  }
  const m = parseRendererMessage('file {"id":"a","data":"Zm9v"}');
  assert.equal(m.tag === 'file' && m.chunk.offset, undefined);
});

test('file infos', () => {
  assert.deepEqual(
    fileInfos([
      { id: 'f1', name: 'a.txt', type: 'text/plain', size: 5 },
      { id: 'f2', name: 'b', size: 0 },
      { id: 'f3', size: 1 },
      'nope',
    ]),
    [{ id: 'f1', name: 'a.txt', type: 'text/plain', size: 5 }, { id: 'f2', name: 'b', type: '', size: 0 }],
  );
  assert.deepEqual(fileInfos(undefined), []);
});

class Upload implements App {
  files = new Files();
  received: [string, Uint8Array][] = [];

  hello(out: Outbox, _: JsonObject): void {
    out.element(ui.file('doc').label('Document').accept('.txt,text/plain').multiple(cel('s.many'))
      .bind('form.doc').onChange(Handler.action('upload')));
    out.element(ui.file('nobind').onChange(Handler.action('upload')));
    out.signal({ many: true });
  }

  action(out: Outbox, a: Action): void {
    for (const info of fileInfos(a.signal('form.doc'))) {
      const data = this.files.take(info);
      assert.ok(data, 'the content arrives first');
      this.received.push([info.name, data]);
    }
    out.signal({ form: { doc: [] } });
  }
}

const picked = (name: string, data: Uint8Array): PickedFile => ({ name, type: 'text/plain', data });

test('picked files reach the app', () => {
  const l = new Loopback(() => new Upload());
  const big = Uint8Array.from({ length: CHUNK_SIZE + 10 }, (_, i) => i);
  assert.ok(l.pickFiles('doc', [picked('a.txt', bytes('hello')), picked('b.bin', big)]));
  const app = l.server.app!;
  assert.deepEqual(app.received, [['a.txt', bytes('hello')], ['b.bin', big]]);
  assert.equal(app.files.total, 0);
  assert.deepEqual(l.client.value('form.doc'), []);
  assert.deepEqual(l.client.takeDiagnostics(), []);
});

test('the bound signal describes the files', () => {
  const l = new Loopback(() => new Upload());
  l.write('many', false);
  const lines = l.client.pickFiles('doc', [picked('a.txt', bytes('hi')), picked('b.txt', new Uint8Array(0))]);
  // Only the first file without `multiple`, then the action.
  assert.deepEqual(lines, [
    'file {"id":"f1","offset":0,"data":"aGk="}\n',
    'action {"name":"upload","signals":{"many":false,"form":{"doc":[{"id":"f1","name":"a.txt","type":"text/plain","size":2}]}}}\n',
  ]);
  assert.equal(l.client.attr('doc', 'accept'), '.txt,text/plain');
});

test('nothing is sent from a disabled control or another component', () => {
  const l = new Loopback(() => new Upload());
  l.server.output.element(ui.file('doc').disabled(true).bind('form.doc'));
  l.server.output.element(ui.input('text').bind('t'));
  l.pump();
  for (const id of ['doc', 'text', 'missing']) assert.ok(!l.pickFiles(id, [picked('a', new Uint8Array([1]))]));
  assert.equal(l.client.value('form.doc'), undefined);
});

test('the content is sent without bind', () => {
  const l = new Loopback(() => new Upload());
  // Without `bind` the content is still sent, but no action can name it.
  const lines = l.client.pickFiles('nobind', [picked('a', new Uint8Array([1, 2]))]);
  assert.equal(lines.length, 2);
  assert.ok(lines[0]!.startsWith('file '));
});

test('a session sends the picked files', () => {
  const sent: string[] = [];
  const s = new Session({ send: (l) => sent.push(l) });
  s.start();
  s.receive('element {"id":"f","type":"file","onChange":{"action":"up"}}\n');
  assert.ok(s.pickFiles('f', [picked('a', bytes('x'))]));
  assert.deepEqual(sent.slice(1), ['file {"id":"f1","offset":0,"data":"eA=="}\n', 'action {"name":"up","signals":{}}\n']);
});
