// A dumped value on one line, for a list row: the stream's dump rows and the Debug page's rows show
// it after the site, and the value tree (`views/value-tree.tsx`) shows the whole value below the list.
//
// It reads the JSON rendering of a value (`crates/nvs-render/src/json.rs`, § *What a node is spelled
// as*): a string is quoted with its escapes, so a value with a line break stays on one line; a list
// is `[…]`, a map `{key: …}` and an instance its class and its properties. Two levels are spelled
// out, and a deeper container is `[…]` or `{…}`. A secret is `secret`, a repeat `#<id>`, and what the
// record cut is `…`. A dump a production server recorded is `$withheld`: it has each value's type
// and size and no value, and is spelled as `withheld`'s text.
//
// What it spends: one string of at most `max` characters per row on screen.

import type { Json } from "./api.ts";

type JsonObject = { [key: string]: Json };

/** The tags the JSON rendering wraps a scalar or a marker in, as an object with one key. */
const TAGS = new Set(["$bytes", "$decimal", "$float", "$enum", "$callable", "$redacted", "$elided", "$cycle", "$span", "$withheld"]);

/** How many levels of containers `preview` spells out. */
const DEPTH = 2;

function isObject(value: Json): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** What a `$withheld` dump says about its values: each one's type, and its size where it has one. */
export function withheld(inner: Json): string {
  const shapes = Array.isArray(inner) ? inner : [];
  const parts = shapes.map((shape) => {
    const s = isObject(shape) ? shape : {};
    const type = typeof s.type === "string" ? s.type : "value";
    if (typeof s.size !== "number") return type;
    const unit = type === "array" ? (s.size === 1 ? "entry" : "entries") : s.size === 1 ? "byte" : "bytes";
    return `${type}, ${s.size} ${unit}`;
  });
  return `Not recorded in production mode. ${parts.length > 0 ? parts.join("; ") : "No value"}.`;
}

/** A tagged node's text, or `null` when `value` is not one. */
function tagged(value: JsonObject): string | null {
  const keys = Object.keys(value);
  if (keys.length !== 1 || !TAGS.has(keys[0]!)) return null;
  const inner = value[keys[0]!]!;
  switch (keys[0]) {
    case "$redacted":
      return "secret";
    case "$elided":
      return "…";
    case "$cycle":
      return `#${String(inner)}`;
    case "$callable":
      return "function";
    case "$withheld":
      return withheld(inner);
    case "$span": {
      const span = isObject(inner) ? inner : {};
      return `${String(span.file ?? "")}:${String(span.line ?? "")}`;
    }
    default:
      return typeof inner === "string" ? inner : JSON.stringify(inner);
  }
}

/** `value` on one line, spelling out `depth` more levels of containers. */
function line(value: Json, depth: number): string {
  if (typeof value === "string") return JSON.stringify(value);
  if (value === null || typeof value !== "object") return String(value);
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    if (depth === 0) return "[…]";
    return `[${value.map((item) => line(item, depth - 1)).join(", ")}]`;
  }
  const tag = tagged(value);
  if (tag !== null) return tag;
  if ("$class" in value) {
    const props = isObject(value.$properties ?? null) ? Object.entries(value.$properties as JsonObject) : [];
    if (props.length === 0) return String(value.$class);
    if (depth === 0) return `${String(value.$class)} {…}`;
    return `${String(value.$class)} {${props.map(([key, item]) => `${key}: ${line(item, depth - 1)}`).join(", ")}}`;
  }
  const entries = Object.entries(value);
  if (entries.length === 0) return "{}";
  if (depth === 0) return "{…}";
  return `{${entries.map(([key, item]) => `${key}: ${line(item, depth - 1)}`).join(", ")}}`;
}

/** What a dump record keeps is the list of the arguments its `Core\Debug::dump` call passed. One
 * argument is the common call, and it is shown alone; several stay a list. */
export function dumped(value: Json): Json {
  return Array.isArray(value) && value.length === 1 ? value[0]! : value;
}

/** `value` on one line of at most `max` characters. A longer one ends in `…`. */
export function preview(value: Json, max = 120): string {
  const text = line(value, DEPTH);
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}
