// A POSIX shell's words, read without running a shell. `sh.ts` takes the command out of Claude Code's
// `eval '…'` with `word`, and `../guard/rewrite.ts` the script out of the call Codex names with `words`.

/** The shell word at the head of `text`, unquoted, and where it ends: `'…'`, `"…"` and `\x` joined until a blank. Null when a quote is not closed. */
export function word(text: string): { word: string; end: number } | null {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i] as string;
    if (c === " " || c === "\t" || c === "\n") return { word: out, end: i };
    if (c === "'") {
      const end = text.indexOf("'", i + 1);
      if (end < 0) return null;
      out += text.slice(i + 1, end);
      i = end;
    } else if (c === '"') {
      for (i++; ; i++) {
        if (i >= text.length) return null;
        const d = text[i] as string;
        if (d === '"') break;
        if (d === "\\") {
          i++;
          if (i >= text.length) return null;
          const e = text[i] as string;
          if (e === '"' || e === "\\" || e === "$" || e === "`") out += e;
          else if (e !== "\n") out += `\\${e}`;
        } else out += d;
      }
    } else if (c === "\\") {
      i++;
      if (i >= text.length) return null;
      out += text[i];
    } else out += c;
  }
  return { word: out, end: text.length };
}

/** Every word of `text`, or null when a quote is not closed. */
export function words(text: string): string[] | null {
  const out: string[] = [];
  let rest = text.trimStart();
  while (rest !== "") {
    const w = word(rest);
    if (w === null) return null;
    out.push(w.word);
    rest = rest.slice(w.end).trimStart();
  }
  return out;
}
