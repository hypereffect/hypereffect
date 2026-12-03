// Files the user picks in a `file` control: the objects the renderer writes
// in the bound signal, the `file` messages that carry the content, and Files,
// which puts the content back together on the server.

import { type Json, type JsonObject, encodeLine, ParseError } from './message.ts';
import { isObject } from './signals.ts';

// The most content one `file` message carries, in bytes. Its line, in
// base64, stays well under the 1 MiB that every receiver accepts.
export const CHUNK_SIZE = 512 * 1024;

// A file the user picked, as the renderer writes it in the bound signal.
export interface FileInfo {
  // Chosen by the renderer, unique within the session. The `file` messages
  // with this id carry the content.
  id: string;
  // The file's name, without any directory.
  name: string;
  // The media type, or '' if the renderer does not know it.
  type: string;
  // The size in bytes.
  size: number;
}

// The files in a bound signal's value, such as action.signal('form.receipt').
// Entries that are not file objects are skipped.
export function fileInfos(v: Json | undefined): FileInfo[] {
  if (!Array.isArray(v)) return [];
  return v.flatMap((f) => {
    if (!isObject(f)) return [];
    const { id, name, type = '', size } = f;
    if (typeof id !== 'string' || typeof name !== 'string' || typeof type !== 'string') return [];
    if (!Number.isSafeInteger(size) || (size as number) < 0) return [];
    return [{ id, name, type, size: size as number }];
  });
}

// One `file` message: part of a file's content.
export class FileChunk {
  id: string;
  // Where data goes in the file. undefined means right after the previous
  // chunk with the same id (0 for the first).
  offset: number | undefined;
  data: Uint8Array;

  constructor(id: string, offset: number | undefined, data: Uint8Array) {
    this.id = id;
    this.offset = offset;
    this.data = data;
  }

  // Splits a file's content into the messages that send it, each with at
  // most CHUNK_SIZE bytes. An empty file is one empty chunk.
  static split(id: string, content: Uint8Array): FileChunk[] {
    const chunks = [];
    for (let at = 0; at < content.length || at === 0; at += CHUNK_SIZE) {
      chunks.push(new FileChunk(id, at, content.subarray(at, at + CHUNK_SIZE)));
    }
    return chunks;
  }

  // Reads a file message's object. Throws ParseError.
  static fromJSON(body: JsonObject): FileChunk {
    const { id, offset, data } = body;
    if (typeof id !== 'string' || id === '') throw new ParseError('invalid', 'id must be a non-empty string');
    if (offset !== undefined && (!Number.isSafeInteger(offset) || (offset as number) < 0)) {
      throw new ParseError('invalid', 'offset must be an integer');
    }
    const bytes = typeof data === 'string' ? decodeBase64(data) : undefined;
    if (!bytes) throw new ParseError('invalid', 'data must be a base64 string');
    return new FileChunk(id, offset as number | undefined, bytes);
  }

  toJSON(): JsonObject {
    const o: JsonObject = { id: this.id };
    if (this.offset !== undefined) o.offset = this.offset;
    o.data = encodeBase64(this.data);
    return o;
  }

  toLine(): string {
    return encodeLine('file', this);
  }
}

// The content of the files a renderer sent, kept by id until the app takes
// it. An app gets the chunks by having a `files` member (see App).
export class Files {
  // The default limit: 32 MiB in all.
  static readonly DEFAULT_LIMIT = 32 * 1024 * 1024;

  private files = new Map<string, Uint8Array>();
  private _total = 0;
  private readonly limit: number;

  // Keeps at most `limit` bytes of content, over all files. Chunks that
  // would go over it are dropped, so their files never complete.
  constructor(limit = Files.DEFAULT_LIMIT) {
    this.limit = limit;
  }

  // Stores a chunk. Returns false, storing nothing, if it would go over the
  // limit or its offset is past the end of what has arrived.
  receive(chunk: FileChunk): boolean {
    let buf = this.files.get(chunk.id) ?? new Uint8Array(0);
    const at = chunk.offset ?? buf.length;
    if (at > buf.length) return false;
    const end = at + chunk.data.length;
    const grows = Math.max(end - buf.length, 0);
    if (this._total + grows > this.limit) return false;
    if (grows > 0) {
      const bigger = new Uint8Array(end);
      bigger.set(buf);
      buf = bigger;
    }
    buf.set(chunk.data, at);
    this.files.set(chunk.id, buf);
    this._total += grows;
    return true;
  }

  // The content of a file, if all of it has arrived.
  get(info: FileInfo): Uint8Array | undefined {
    const buf = this.files.get(info.id);
    return buf?.length === info.size ? buf : undefined;
  }

  // Like get, and forgets the file.
  take(info: FileInfo): Uint8Array | undefined {
    return this.get(info) && this.remove(info.id);
  }

  // Forgets a file, complete or not, and returns what had arrived.
  remove(id: string): Uint8Array | undefined {
    const buf = this.files.get(id);
    if (!buf) return undefined;
    this.files.delete(id);
    this._total -= buf.length;
    return buf;
  }

  // The bytes kept, over all files.
  get total(): number {
    return this._total;
  }
}

// Standard base64 with padding (RFC 4648, section 4).
export function encodeBase64(data: Uint8Array): string {
  let s = '';
  for (let i = 0; i < data.length; i += 0x8000) {
    s += String.fromCharCode(...data.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

// Decodes standard base64. Padding is optional; anything else outside the
// alphabet gives undefined.
export function decodeBase64(s: string): Uint8Array | undefined {
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(s)) return undefined;
  let bin;
  try {
    bin = atob(s.replace(/=+$/, ''));
  } catch {
    return undefined;
  }
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
