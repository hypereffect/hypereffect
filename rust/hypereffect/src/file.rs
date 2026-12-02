//! Files the user picks in a `file` control: the objects the renderer writes
//! in the bound signal, the `file` messages that carry the content, and
//! [`Files`], which puts the content back together on the server.
//!
//! ```
//! use hypereffect::file::{FileChunk, FileInfo, Files};
//! use hypereffect::json;
//!
//! let mut files = Files::new();
//! for chunk in FileChunk::split("f1", b"hello") {
//!     let line = chunk.to_line();
//!     assert_eq!(line, "file {\"id\":\"f1\",\"offset\":0,\"data\":\"aGVsbG8=\"}\n");
//!     files.receive(chunk);
//! }
//! let picked = json!([{"id": "f1", "name": "a.txt", "type": "text/plain", "size": 5}]);
//! let info = &FileInfo::list(&picked)[0];
//! assert_eq!(files.take(info).as_deref(), Some(&b"hello"[..]));
//! ```

use crate::message::{encode_line, ParseError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The most content one `file` message carries, in bytes. Its line, in
/// base64, stays well under the 1 MiB that every receiver accepts.
pub const CHUNK_SIZE: usize = 512 * 1024;

/// A file the user picked, as the renderer writes it in the bound signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Chosen by the renderer, unique within the session. The `file`
    /// messages with this id carry the content.
    pub id: String,
    /// The file's name, without any directory.
    pub name: String,
    /// The media type, or `""` if the renderer does not know it.
    #[serde(rename = "type", default)]
    pub mime: String,
    /// The size in bytes.
    pub size: u64,
}

impl FileInfo {
    /// The files in a bound signal's value, such as
    /// `action.signal("form.receipt")`. Entries that are not file objects are
    /// skipped.
    pub fn list(v: &Value) -> Vec<FileInfo> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|f| serde_json::from_value(f.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// One `file` message: part of a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk {
    pub id: String,
    /// Where `data` goes in the file. `None` means right after the previous
    /// chunk with the same id (0 for the first).
    pub offset: Option<u64>,
    pub data: Vec<u8>,
}

impl FileChunk {
    /// Splits a file's content into the messages that send it, each with at
    /// most [`CHUNK_SIZE`] bytes. An empty file is one empty chunk.
    pub fn split(id: &str, content: &[u8]) -> Vec<FileChunk> {
        if content.is_empty() {
            return vec![FileChunk {
                id: id.to_string(),
                offset: Some(0),
                data: Vec::new(),
            }];
        }
        content
            .chunks(CHUNK_SIZE)
            .enumerate()
            .map(|(i, data)| FileChunk {
                id: id.to_string(),
                offset: Some((i * CHUNK_SIZE) as u64),
                data: data.to_vec(),
            })
            .collect()
    }

    pub fn from_map(body: &Map<String, Value>) -> Result<Self, ParseError> {
        let id = match body.get("id") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            _ => return Err(ParseError::Invalid("id must be a non-empty string".into())),
        };
        let offset = match body.get("offset") {
            None => None,
            Some(v) => Some(
                v.as_u64()
                    .ok_or_else(|| ParseError::Invalid("offset must be an integer".into()))?,
            ),
        };
        let data = body
            .get("data")
            .and_then(Value::as_str)
            .and_then(decode_base64)
            .ok_or_else(|| ParseError::Invalid("data must be a base64 string".into()))?;
        Ok(FileChunk { id, offset, data })
    }

    pub fn to_line(&self) -> String {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        if let Some(o) = self.offset {
            m.insert("offset".into(), o.into());
        }
        m.insert("data".into(), encode_base64(&self.data).into());
        encode_line("file", &m)
    }
}

/// The content of the files a renderer sent, kept by id until the app takes
/// it. A server gets one per session from [`App::files`](crate::App::files).
#[derive(Debug)]
pub struct Files {
    files: HashMap<String, Vec<u8>>,
    total: usize,
    limit: usize,
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

impl Files {
    /// The limit of [`Files::new`]: 32 MiB in all.
    pub const DEFAULT_LIMIT: usize = 32 * 1024 * 1024;

    /// Keeps at most [`Files::DEFAULT_LIMIT`] bytes.
    pub fn new() -> Self {
        Self::with_limit(Self::DEFAULT_LIMIT)
    }

    /// Keeps at most `limit` bytes of content, over all files. Chunks that
    /// would go over it are dropped, so their files never complete.
    pub fn with_limit(limit: usize) -> Self {
        Files {
            files: HashMap::new(),
            total: 0,
            limit,
        }
    }

    /// Stores a chunk. Returns `false`, storing nothing, if it would go over
    /// the limit or its offset is past the end of what has arrived.
    pub fn receive(&mut self, chunk: FileChunk) -> bool {
        let buf = self.files.entry(chunk.id).or_default();
        let at = chunk
            .offset
            .map_or(buf.len(), |o| usize::try_from(o).unwrap_or(usize::MAX));
        if at > buf.len() {
            return false;
        }
        let grows = (at + chunk.data.len()).saturating_sub(buf.len());
        if self.total + grows > self.limit {
            return false;
        }
        let end = at + chunk.data.len();
        if end > buf.len() {
            buf.resize(end, 0);
        }
        buf[at..end].copy_from_slice(&chunk.data);
        self.total += grows;
        true
    }

    /// The content of a file, if all of it has arrived.
    pub fn get(&self, info: &FileInfo) -> Option<&[u8]> {
        let buf = self.files.get(&info.id)?;
        (buf.len() as u64 == info.size).then_some(buf.as_slice())
    }

    /// Like [`get`](Self::get), and forgets the file.
    pub fn take(&mut self, info: &FileInfo) -> Option<Vec<u8>> {
        self.get(info)?;
        self.remove(&info.id)
    }

    /// Forgets a file, complete or not, and returns what had arrived.
    pub fn remove(&mut self, id: &str) -> Option<Vec<u8>> {
        let buf = self.files.remove(id)?;
        self.total -= buf.len();
        Some(buf)
    }

    /// The bytes kept, over all files.
    pub fn total(&self) -> usize {
        self.total
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (RFC 4648, section 4).
pub fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes standard base64. Padding is optional; anything else outside the
/// alphabet is an error.
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    if s.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut n = 0u32;
    let mut bits = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for (raw, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode_base64(raw.as_bytes()), enc);
            assert_eq!(decode_base64(enc).unwrap(), raw.as_bytes());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode_base64(&encode_base64(&all)).unwrap(), all);
        assert_eq!(decode_base64("Zm8").unwrap(), b"fo");
        assert!(decode_base64("Zm9v!").is_none());
        assert!(decode_base64("Z").is_none());
    }

    #[test]
    fn split_and_reassemble() {
        let content: Vec<u8> = (0..CHUNK_SIZE * 2 + 7).map(|i| i as u8).collect();
        let chunks = FileChunk::split("f1", &content);
        assert_eq!(chunks.len(), 3);
        let mut files = Files::new();
        let info = FileInfo {
            id: "f1".into(),
            name: "x".into(),
            mime: String::new(),
            size: content.len() as u64,
        };
        for c in chunks {
            let line = c.to_line();
            assert!(line.len() < 1024 * 1024);
            let (tag, body) = crate::message::parse_line(line.trim_end()).unwrap();
            assert_eq!(tag, "file");
            assert!(files.get(&info).is_none());
            assert!(files.receive(FileChunk::from_map(&body).unwrap()));
        }
        assert_eq!(files.total(), content.len());
        assert_eq!(files.take(&info).unwrap(), content);
        assert_eq!(files.total(), 0);
    }

    #[test]
    fn offsets_and_limits() {
        let mut files = Files::with_limit(6);
        let chunk = |offset, data: &[u8]| FileChunk {
            id: "a".into(),
            offset,
            data: data.to_vec(),
        };
        assert!(files.receive(chunk(None, b"abc")));
        assert!(files.receive(chunk(None, b"de")));
        assert!(!files.receive(chunk(Some(9), b"z")), "a gap");
        assert!(files.receive(chunk(Some(1), b"BC")), "a resent part");
        assert!(!files.receive(chunk(None, b"fg")), "over the limit");
        assert!(files.receive(chunk(None, b"f")));
        assert_eq!(files.remove("a").unwrap(), b"aBCdef");
        let empty = FileChunk::split("e", b"");
        assert_eq!(empty.len(), 1);
        assert!(files.receive(empty[0].clone()));
        let info = FileInfo {
            id: "e".into(),
            name: "e".into(),
            mime: String::new(),
            size: 0,
        };
        assert_eq!(files.get(&info), Some(&[][..]));
    }

    #[test]
    fn invalid_messages() {
        let parse = |s: &str| FileChunk::from_map(&serde_json::from_str(s).unwrap());
        assert!(parse(r#"{"data":"Zm9v"}"#).is_err());
        assert!(parse(r#"{"id":"a","data":"Zm9v!"}"#).is_err());
        assert!(parse(r#"{"id":"a","offset":-1,"data":""}"#).is_err());
        assert_eq!(parse(r#"{"id":"a","data":"Zm9v"}"#).unwrap().offset, None);
    }
}
