'use strict';

const withheld = 'Документ недоступен. После восстановления доступа откройте его заново.';

// TextDocumentContentProvider is bypassed on a cache hit. Keep the exact URI
// and read generation of each delivery, never the text or the editor model.
function registerView(vscode, context, {scheme, client, rustIndex, read, onRefusal, onClose, onConceal}) {
  const {workspace} = vscode;
  const events = new vscode.EventEmitter(), delivered = new Map();
  let generation = 0, disposed = false;
  const subscribe = item => context.subscriptions.push(item);
  const ownScheme = uri => uri.scheme === scheme && !uri.query && !uri.fragment;
  function stale(uri) {
    if (!ownScheme(uri)) return false;
    const entry = delivered.get(uri.authority);
    return entry && entry.path === uri.path && entry.generation !== generation;
  }
  function conceal(doc) {
    if (disposed || doc.isClosed || doc.isDirty || !stale(doc.uri)) return;
    if (doc.lineCount === 1 && doc.lineAt(0).text === withheld) return;
    onConceal?.(doc);
    events.fire(doc.uri);
  }
  subscribe(events);
  subscribe(workspace.registerTextDocumentContentProvider(scheme, {
    onDidChange:events.event,
    provideTextDocumentContent(uri) {
      // A replacement is only for a live read-only model. A stale URI
      // cannot reopen a closed model, even after a new grant.
      if (stale(uri) && workspace.textDocuments?.some(doc => !doc.isClosed && !doc.isDirty &&
          doc.uri.authority === uri.authority && stale(doc.uri))) return withheld;
      const started = generation;
      return read(uri, text => {
        if (disposed || started !== generation) throw new Error('UNKNOWN_VIEW_HANDLE');
        delivered.set(uri.authority, {path:uri.path, generation});
        return text;
      });
    },
  }));
  if (rustIndex?.readRefused && client.onDidRejectProject)
    subscribe(client.onDidRejectProject((command, code) => {
      if (disposed || !rustIndex.readRefused(command, code)) return;
      generation++;
      try { onRefusal(code); }
      finally { for (const doc of workspace.textDocuments ?? []) conceal(doc); }
    }));
  // The host can publish a model (or an old reply) after the refusal.
  if (workspace.onDidOpenTextDocument) subscribe(workspace.onDidOpenTextDocument(conceal));
  if (workspace.onDidChangeTextDocument) subscribe(workspace.onDidChangeTextDocument(event => conceal(event.document)));
  subscribe(workspace.onDidCloseTextDocument(doc => {
    const {uri} = doc;
    if (!ownScheme(uri)) return;
    // A language change emits close/open for the same, still-live model.
    if (doc.isClosed === false && workspace.textDocuments?.includes(doc)) return;
    if (delivered.get(uri.authority)?.path === uri.path) delivered.delete(uri.authority);
    onClose?.(doc);
  }));
  subscribe({dispose() { disposed = true; delivered.clear(); }});
  return () => generation;
}

module.exports = {registerView};
