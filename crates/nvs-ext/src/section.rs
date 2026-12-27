//! The two custom sections of a `.nvsx`, found at the component's top level.
//!
//! `wasmparser` walks the binary, because the component format is an external specification and
//! is not ours to parse by hand. Nothing here validates the component: that is the engine's check,
//! made at load. A custom section inside a nested module or component is not the extension's, so
//! only the outermost component's count.

use wasmparser::{CanonicalFunction, CanonicalOption, Chunk, Encoding, Parser, Payload};

use crate::{Malformed, malformed};

/// The custom section holding the manifest JSON.
pub const MANIFEST: &str = "nvs.manifest";

/// The custom section holding the Novis source files.
pub const SOURCE: &str = "nvs.source";

/// The payloads of the two sections, borrowed from the file. A section the file does not carry is
/// `None`; whether that is allowed is the loader's call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sections<'a> {
    /// The `nvs.manifest` payload.
    pub manifest: Option<&'a [u8]>,
    /// The `nvs.source` payload.
    pub source: Option<&'a [u8]>,
}

/// Whether a function that the component `bytes` lifts or lowers has its texts in another encoding
/// than UTF-8, in any component nested in it too. The type of a function does not say it. Bytes
/// that do not read count as such a component.
///
/// **What it costs:** one walk over the headers of the file's sections and function bodies, once
/// per load.
pub fn has_wide_text(bytes: &[u8]) -> bool {
    Parser::new(0)
        .parse_all(bytes)
        .any(|payload| match payload {
            Ok(Payload::ComponentCanonicalSection(functions)) => functions
                .into_iter()
                .any(|function| function.map_or(true, |function| is_wide(&function))),
            Ok(_) => false,
            Err(_) => true,
        })
}

fn is_wide(function: &CanonicalFunction) -> bool {
    let (CanonicalFunction::Lift { options, .. } | CanonicalFunction::Lower { options, .. }) =
        function
    else {
        return false;
    };
    options.iter().any(|option| {
        matches!(
            option,
            CanonicalOption::UTF16 | CanonicalOption::CompactUTF16
        )
    })
}

/// The two sections of the component `bytes`. A core module, bytes that are not WebAssembly, and a
/// section written twice are refused.
///
/// Only the outer component is walked. A nested module or component is skipped by its length and
/// never parsed: its sections are not the extension's, and the built-in components nest large
/// ones that every `nvs run` would otherwise read at start.
pub fn read(bytes: &[u8]) -> Result<Sections<'_>, Malformed> {
    let mut sections = Sections::default();
    let mut parser = Parser::new(0);
    let mut rest = bytes;
    loop {
        let (payload, consumed) = match parser
            .parse(rest, true)
            .map_err(|err| malformed(format!("the file is not WebAssembly: {err}")))?
        {
            Chunk::Parsed { payload, consumed } => (payload, consumed),
            Chunk::NeedMoreData(_) => {
                return Err(malformed(
                    "the file is not WebAssembly: it ends inside a section",
                ));
            }
        };
        rest = &rest[consumed..];
        match payload {
            Payload::Version {
                encoding: Encoding::Module,
                ..
            } => {
                return Err(malformed(
                    "the file is a WebAssembly module, not a component",
                ));
            }
            // The outer parser has already counted these bytes, so they are stepped over here.
            Payload::ModuleSection {
                unchecked_range, ..
            }
            | Payload::ComponentSection {
                unchecked_range, ..
            } => {
                let len = usize::try_from(unchecked_range.end - unchecked_range.start)
                    .ok()
                    .filter(|len| *len <= rest.len())
                    .ok_or_else(|| {
                        malformed("the file is not WebAssembly: a nested module runs past its end")
                    })?;
                rest = &rest[len..];
            }
            Payload::End(_) => return Ok(sections),
            Payload::CustomSection(custom) => {
                let slot = match custom.name() {
                    MANIFEST => &mut sections.manifest,
                    SOURCE => &mut sections.source,
                    _ => continue,
                };
                if slot.is_some() {
                    return Err(malformed(format!(
                        "the section `{}` appears twice",
                        custom.name()
                    )));
                }
                *slot = Some(custom.data());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::has_wide_text;

    /// The encoding is found on a lifted and on a lowered function, and in a nested component.
    #[test]
    fn a_text_that_is_not_utf8_is_found_in_any_function_of_a_component() {
        let lifted = |encoding: &str| {
            format!(
                r#"(core module $m (memory (export "memory") 1)
                     (func (export "text") (result i32) (i32.const 0)))
                   (core instance $i (instantiate $m))
                   (alias core export $i "memory" (core memory $mem))
                   (func (export "text") (result string)
                     (canon lift (core func $i "text") (memory $mem) {encoding}))"#
            )
        };
        let lowered = |encoding: &str| {
            format!(
                r#"(import "log" (func $log (param "text" string)))
                   (core module $m (memory (export "memory") 1))
                   (core instance $i (instantiate $m))
                   (alias core export $i "memory" (core memory $mem))
                   (core func (canon lower (func $log) (memory $mem) {encoding}))"#
            )
        };
        let wide = |inner: String| {
            let bytes = wat::parse_str(format!("(component {inner})")).expect("it parses");
            has_wide_text(&bytes)
        };
        for encoding in ["string-encoding=utf16", "string-encoding=latin1+utf16"] {
            assert!(wide(lifted(encoding)), "lifted as {encoding}");
            assert!(wide(lowered(encoding)), "lowered as {encoding}");
            assert!(
                wide(format!("(component {})", lifted(encoding))),
                "nested with {encoding}"
            );
        }
        for encoding in ["", "string-encoding=utf8"] {
            assert!(!wide(lifted(encoding)), "lifted as `{encoding}`");
            assert!(!wide(lowered(encoding)), "lowered as `{encoding}`");
        }
        assert!(has_wide_text(b"no component"));
    }
}
