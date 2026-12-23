'use strict';

// Only declaration locations are reused. Core must supply verified module bytes
// for the selected snapshot on every open. No text or SourceRef lives here.
const declaration = /^\s*(?:Процедура|Функция|Procedure|Function)\s+([\p{L}_][\p{L}\p{N}_]*)\s*\(/iu;
function declarations(text) {
  const lines = new Map();
  let number = 0;
  for (const line of text.split(/\r\n?|\n/)) {
    const match = declaration.exec(line);
    if (match) {
      const key = match[1].toLowerCase();
      // Conditional compilation and duplicate declarations need disambiguation.
      lines.set(key, lines.has(key) ? null : number);
      if (lines.size > 4096) throw new Error('MODULE_INDEX_LIMIT');
    }
    number++;
  }
  return lines;
}

class ModuleIndex {
  constructor() { this.byPath = new Map(); }
  clear() { this.byPath.clear(); }
  locate(ref, text, handler) {
    const key = JSON.stringify([ref.snapshot.project_id, ref.layer_id, ref.relative_path]);
    let entry = this.byPath.get(key);
    if (entry?.digest !== ref.raw_sha256) {
      entry = {digest:ref.raw_sha256, lines:declarations(text)};
    }
    this.byPath.delete(key);
    this.byPath.set(key, entry);
    if (this.byPath.size > 64) this.byPath.delete(this.byPath.keys().next().value);
    const line = entry.lines.get(handler.toLowerCase());
    if (line === null) throw new Error('AMBIGUOUS_FORM_HANDLER');
    if (line === undefined) throw new Error('FORM_HANDLER_NOT_FOUND');
    return line;
  }
}
module.exports = {ModuleIndex, declarations};
