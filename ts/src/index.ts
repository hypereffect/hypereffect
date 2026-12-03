// Types and helpers for hypereffect (https://hypereffect.dev), a small
// hypermedia protocol for server-driven UI.
//
// - Elements, handlers, server and renderer messages, and the line framing.
//   Building an interface looks like
//   ui.text('title').parent('main').variant('h1').text('Inbox').
// - Signals: merge patch, local signals and signal paths.
// - The components, their attributes and nesting rules.
// - Files picked in a `file` control, and putting their content back
//   together on the server.
// - An App interface for per-session logic, and a Server that drives one
//   from any transport.
//
// The renderer side is in 'hypereffect/client'.

export * from './components.ts';
export * from './file.ts';
export * from './message.ts';
export * from './server.ts';
export * from './signals.ts';
