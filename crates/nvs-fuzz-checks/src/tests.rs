use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

/// A target's name, the directory its seeds are in, and its check.
type Target = (&'static str, &'static str, fn(&[u8]));

/// Each target with a check, the directory under `fuzz/seeds/` its inputs are
/// in, and the check. `ast` reads `parse`'s seeds, since both take one source
/// text, and `json_reader` reads `json`'s, since both take one JSON text.
const TARGETS: [Target; 52] = [
    ("ast", "parse", crate::ast),
    ("browser_keys", "browser_keys", crate::browser_keys),
    ("certificate", "certificate", crate::certificate),
    ("checked_texts", "checked_texts", crate::checked_texts),
    ("conditional", "conditional", crate::conditional),
    ("cookie", "cookie", crate::cookie),
    ("csv", "csv", crate::csv),
    ("decompress", "decompress", crate::decompress),
    ("event_stream", "event_stream", crate::event_stream),
    ("form_fields", "form_fields", crate::form_fields),
    ("formulas", "formulas", crate::formulas),
    ("ftp_listing", "ftp_listing", crate::ftp_listing),
    ("ftp_reply", "ftp_reply", crate::ftp_reply),
    ("html", "html", crate::html),
    ("hyper_head", "hyper_head", crate::hyper_head),
    ("image_path", "image_path", crate::image_path),
    ("imap", "imap", crate::imap),
    ("json", "json", crate::json),
    ("json_reader", "json", crate::json_reader),
    ("jwe", "jwe", crate::jwe),
    ("jwt", "jwt", crate::jwt),
    ("ldap", "ldap", crate::ldap),
    ("lex", "lex", crate::lex),
    ("mail_parse", "mail_parse", crate::mail_parse),
    ("mail_replies", "mail_replies", crate::mail_replies),
    ("markdown", "markdown", crate::markdown),
    (
        "markdown_from_html",
        "markdown_from_html",
        crate::markdown_from_html,
    ),
    ("multipart", "multipart", crate::multipart),
    ("mysql", "mysql", crate::mysql),
    ("parse", "parse", crate::parse),
    ("pdf_read", "pdf_read", crate::pdf_read),
    ("postgres", "postgres", crate::postgres),
    ("prefix", "prefix", crate::prefix),
    ("proxy_headers", "proxy_headers", crate::proxy_headers),
    ("redis", "redis", crate::redis),
    ("regex", "regex", crate::regex),
    ("reply_body", "reply_body", crate::reply_body),
    ("reply_head", "reply_head", crate::reply_head),
    ("request_head", "request_head", crate::request_head),
    ("runtime_arrays", "runtime_arrays", crate::runtime_arrays),
    ("runtime_objects", "runtime_objects", crate::runtime_objects),
    ("runtime_strings", "runtime_strings", crate::runtime_strings),
    ("serialize", "serialize", crate::serialize),
    ("sftp_message", "sftp_message", crate::sftp_message),
    (
        "socket_handshake",
        "socket_handshake",
        crate::socket_handshake,
    ),
    ("spreadsheet", "spreadsheet", crate::spreadsheet),
    ("ssh_packet", "ssh_packet", crate::ssh_packet),
    ("tds", "tds", crate::tds),
    ("texts", "texts", crate::texts),
    ("uri", "uri", crate::uri),
    ("xml", "xml", crate::xml),
    ("zip_read", "zip_read", crate::zip_read),
];

/// Every file under `fuzz/seeds/<dir>/`, sorted. A directory that does not
/// exist holds no inputs.
pub(crate) fn seeds(dir: &str) -> Vec<PathBuf> {
    let dir = nvs_repo::path(&format!("fuzz/seeds/{dir}"));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut seeds: Vec<PathBuf> = entries
        .map(|entry| entry.expect("a readable seed").path())
        .filter(|path| path.is_file())
        .collect();
    seeds.sort();
    seeds
}

/// The text a caught panic carries.
pub(crate) fn message(cause: &(dyn std::any::Any + Send)) -> &str {
    cause
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| cause.downcast_ref::<&str>().copied())
        .unwrap_or("a panic with no message")
}

#[test]
#[cfg_attr(
    miri,
    ignore = "parses, renders and decodes every saved input, which Miri takes minutes for"
)]
fn every_saved_fuzz_input_passes_its_targets_check() {
    let mut checked = 0usize;
    let mut failed = Vec::new();
    for (target, dir, check) in TARGETS {
        for seed in seeds(dir) {
            let data = std::fs::read(&seed)
                .unwrap_or_else(|why| panic!("{} is readable: {why}", seed.display()));
            checked += 1;
            if let Err(cause) = catch_unwind(AssertUnwindSafe(|| check(&data))) {
                failed.push(format!(
                    "{} fails the `{target}` check: {}",
                    seed.display(),
                    message(&*cause)
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    // `fuzz/seeds/` is committed, so finding none means the path is wrong.
    assert!(checked > 0, "no seed was found under fuzz/seeds/");
}

/// The readers of tokens, passkeys and push subscriptions accept what the fixed
/// keys signed. Without this, a reader that refused every input would pass each
/// check, because a check states only what must never be accepted.
#[test]
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
fn what_the_fixed_keys_signed_is_accepted() {
    use nvs_stdlib::fuzz::{
        JWT_AUDIENCE, JWT_ISSUER, JWT_NOW, JwtPair, PASSKEY_ID, PasskeyAlgorithm, jwt_issued,
        jwt_key_set, jwt_shared_token, jwt_verified, passkey_attestation_object, passkey_auth_data,
        passkey_client_data, passkey_registration, passkey_registration_reply, passkey_sign_in,
        passkey_sign_in_reply, passkey_signed_bytes,
    };

    let key = [7; 32];
    let shared = jwt_shared_token(br#"{"alg":"HS256"}"#, br#"{"exp":4102444800}"#, &key);
    assert!(jwt_verified(&shared, &key), "a shared key's token");

    for pair in [JwtPair::P256, JwtPair::Ed25519] {
        let set = jwt_key_set(&format!(r#"{{"keys":[{}]}}"#, pair.jwk()), None)
            .expect("the fixed key is a set");
        let header = format!(r#"{{"alg":"{}"}}"#, pair.alg());
        let claims = format!(
            r#"{{"iss":"{JWT_ISSUER}","aud":"{JWT_AUDIENCE}","exp":{}}}"#,
            JWT_NOW + 600
        );
        let token = pair.token(header.as_bytes(), claims.as_bytes());
        assert_eq!(jwt_issued(&token, &set), Some(claims), "{pair:?}'s token");
    }

    for algorithm in [PasskeyAlgorithm::Es256, PasskeyAlgorithm::Ed25519] {
        let client = passkey_client_data("webauthn.create");
        let length = u16::try_from(PASSKEY_ID.len()).expect("the id is short");
        let mut attested = vec![0; 16];
        attested.extend_from_slice(&length.to_be_bytes());
        attested.extend_from_slice(PASSKEY_ID);
        attested.extend_from_slice(&algorithm.cose());
        // The flags: present, verified, and a new passkey.
        let object = passkey_attestation_object(&passkey_auth_data(0x45, 1, &attested));
        let reply = passkey_registration_reply(PASSKEY_ID, client.as_bytes(), &object);
        let new = passkey_registration(&reply).expect("a registration is accepted");
        assert_eq!((new.algorithm, new.sign_count), (algorithm, 1));

        let client = passkey_client_data("webauthn.get");
        let auth = passkey_auth_data(0x05, 2, &[]);
        let signature = algorithm.sign(&passkey_signed_bytes(client.as_bytes(), &auth));
        let reply = passkey_sign_in_reply(PASSKEY_ID, client.as_bytes(), &auth, &signature);
        assert_eq!(passkey_sign_in(&reply, algorithm, 1), Some(2));
    }
}

/// Each named seed of the `mail_parse` target gives the bodies and the file that
/// its reader takes out: `winmail.dat`, an Outlook `.msg`, S/MIME signed content
/// and uuencoded files. A reader that refuses a seed gives the message without
/// them, and a check over refused input proves nothing.
#[test]
fn each_mail_seed_reaches_its_reader() {
    /// What one seed gives: its number of files, whether it has a text and an
    /// HTML body, and the name of one file with the start of its bytes.
    struct Expected {
        seed: &'static str,
        files: usize,
        text: bool,
        html: bool,
        name: &'static str,
        start: &'static [u8],
    }
    let row = |seed, files, (text, html), name, start| Expected {
        seed,
        files,
        text,
        html,
        name,
        start,
    };
    let (both, text) = ((true, true), (true, false));
    let pdf = b"%PDF-1.7".as_slice();
    let list = b"item,count".as_slice();

    for expected in [
        row("winmail_dat", 2, both, "Order 42.pdf", pdf),
        row("winmail_dat_props", 1, both, "list.csv", list),
        row("outlook_msg", 1, both, "invoice.pdf", pdf),
        row("smime_signed", 1, text, "list.csv", list),
        row("smime_signed_ber", 1, text, "list.csv", list),
        row("uuencoded_text", 1, text, "list.csv", list),
        row("uuencoded_part", 1, text, "list.csv", list),
    ] {
        let name = expected.seed;
        let path = nvs_repo::path(&format!("fuzz/seeds/mail_parse/{name}"));
        let raw = std::fs::read(&path)
            .unwrap_or_else(|why| panic!("{} is readable: {why}", path.display()));
        let parts = nvs_stdlib::fuzz::mail_parts(&raw);
        assert_eq!(parts.files.len(), expected.files, "{name}'s files");
        assert_eq!(parts.text.is_some(), expected.text, "{name}'s text");
        assert_eq!(parts.html.is_some(), expected.html, "{name}'s HTML");
        assert!(
            parts.files.iter().any(|(file, data)| {
                file.as_deref() == Some(expected.name) && data.starts_with(expected.start)
            }),
            "{name} gives {} with its bytes",
            expected.name
        );
    }
}

/// Each seed of the `spreadsheet` target opens under the check's bound, and a sheet of it
/// gives a row. The seeds named after links, notes, names, pictures, tables or macros give
/// each of them. A check over refused files proves nothing.
#[test]
#[cfg_attr(
    miri,
    ignore = "decompresses and parses every workbook seed, which Miri takes minutes for"
)]
fn each_workbook_seed_reaches_its_reader() {
    use nvs_spreadsheet::read::{ReadOptions, Reader, SheetKind};

    for path in seeds("spreadsheet") {
        let name = path.file_name().unwrap().to_str().unwrap();
        // Two workbooks of the extras alone. No sheet of theirs has a cell.
        let no_rows = ["xlsb_external_link", "xlsb_links_notes_names_images_tables"];
        // Six damaged workbooks. A read of their sheets gives an error. The number cells of the
        // last two have the text `1e999` and `NaN`, and neither is a number a sheet can have.
        let damaged = [
            "xlsb_array_without_columns",
            "xlsb_column_past_the_grid",
            "xlsb_largest_column",
            "xlsb_part_cut_short",
            "xlsx_number_infinite",
            "xlsx_number_nan",
        ];
        if damaged.contains(&name) {
            continue;
        }
        let raw = std::fs::read(&path).unwrap();
        let file = crate::spreadsheet::File(&raw);
        let mut reader = Reader::open(&file, crate::spreadsheet::BOUND)
            .unwrap_or_else(|why| panic!("{name} opens: {why:?}"));
        let sheets = reader
            .sheets(&file)
            .unwrap_or_else(|why| panic!("{name} lists its sheets: {why:?}"));
        let rows = sheets
            .iter()
            .filter(|sheet| sheet.kind != SheetKind::Chartsheet)
            .any(|sheet| {
                let options = ReadOptions {
                    sheet: sheet.name.clone(),
                    ..ReadOptions::default()
                };
                reader
                    .rows(&file, &options, 12)
                    .is_ok_and(|batch| !batch.rows.is_empty())
            });
        assert_eq!(rows, !no_rows.contains(&name), "{name} gives rows");
        if name.contains("macros") {
            assert!(!reader.macros(&file).unwrap().is_empty(), "{name}'s macros");
        }
        if name.contains("names") && !name.contains("namespaces") {
            assert!(!reader.names(&file).unwrap().is_empty(), "{name}'s names");
        }
        let any = |count: &dyn Fn(&str) -> usize| sheets.iter().any(|sheet| count(&sheet.name) > 0);
        if name.contains("links") {
            let links = |sheet: &str| reader.links(&file, sheet).unwrap().len();
            assert!(any(&links), "{name}'s links");
        }
        if name.contains("notes") {
            let notes = |sheet: &str| reader.notes(&file, sheet).unwrap().len();
            assert!(any(&notes), "{name}'s notes");
        }
        if name.contains("images") {
            let images = |sheet: &str| reader.images(&file, sheet).unwrap().len();
            assert!(any(&images), "{name}'s pictures");
        }
        if name.contains("tables") {
            let tables = |sheet: &str| reader.tables(&file, sheet).unwrap().len();
            assert!(any(&tables), "{name}'s tables");
        }
    }
}

/// Each seed of the `formulas` target computes most of its formulas, except the ones named after
/// a limit. A check over text the parser refuses proves nothing.
#[test]
fn each_formula_seed_reaches_the_evaluator() {
    let mut checked = 0;
    for path in seeds("formulas") {
        let name = path.file_name().unwrap().to_str().unwrap();
        if !name.starts_with("functions") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let (mut book, cells) = crate::formulas::book(&text);
        let missed = book.evaluate().len();
        assert!(
            missed * 2 < cells.len(),
            "{name} computes {} of its {} formulas",
            cells.len() - missed,
            cells.len()
        );
        checked += 1;
    }
    assert!(checked > 0, "no seed of functions was found");
}

/// Each named seed of the `pdf_read` target gives its pages, its files and the text of its first
/// page under the check's bound.
#[test]
#[cfg_attr(
    miri,
    ignore = "decompresses and parses every PDF seed, which Miri takes minutes for"
)]
fn each_pdf_seed_reaches_its_reader() {
    use nvs_pdf::read::{read, text};

    for (name, pages, files, first) in [
        ("text", 1, 0, "Shop invoice\nTotal: 42"),
        ("to_unicode", 1, 0, "Shopabc"),
        ("attachments", 1, 2, ""),
        ("form", 1, 0, "Letterhead\nLetterhead"),
        ("filters", 1, 0, "Hex\nRow\nRun"),
        ("object_stream", 1, 0, "Shop invoice\nTotal: 42"),
        ("shared_tree", 1, 1, ""),
        ("rendered_invoice", 1, 1, "Invoice"),
        ("rendered_letterhead", 2, 0, "Shop letterhead\nOne"),
    ] {
        let path = nvs_repo::path(&format!("fuzz/seeds/pdf_read/{name}"));
        let raw = std::fs::read(&path)
            .unwrap_or_else(|why| panic!("{} is readable: {why}", path.display()));
        let bound = crate::pdf_read::BOUND;
        let (file, info) = read(raw, bound).unwrap_or_else(|why| panic!("{name} opens: {why:?}"));
        assert_eq!(info.page_count, pages, "{name}'s pages");
        assert_eq!(info.attachments.len(), files, "{name}'s files");
        assert_eq!(text(&file, &[1], bound).unwrap(), [first], "{name}'s text");
    }
}

/// Every saved input of the `compile` target. They stay out of [`TARGETS`],
/// because each runs the whole compiler and the matrix below is this
/// target's other half.
#[test]
#[cfg_attr(miri, ignore = "runs the whole compiler over each input")]
fn compile_seeds_never_panic() {
    let seeds = seeds("compile");
    assert!(
        !seeds.is_empty(),
        "no seed was found under fuzz/seeds/compile/"
    );
    let mut failed = Vec::new();
    for seed in &seeds {
        let data = std::fs::read(seed)
            .unwrap_or_else(|why| panic!("{} is readable: {why}", seed.display()));
        if let Err(cause) = catch_unwind(AssertUnwindSafe(|| crate::compile(&data))) {
            failed.push(format!("{}: {}", seed.display(), message(&*cause)));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A kind of body a construct can be written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    /// The file's own statements.
    Script,
    Method,
    StaticMethod,
    Generator,
    StaticGenerator,
    /// An anonymous function with a block body, in the body named.
    Block(Host),
    /// An anonymous function with an expression body, in the body named.
    Arrow(Host),
}

/// A body an anonymous function is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    Script,
    Method,
    StaticMethod,
    Generator,
    StaticGenerator,
}

impl Host {
    const ALL: [Self; 5] = [
        Self::Script,
        Self::Method,
        Self::StaticMethod,
        Self::Generator,
        Self::StaticGenerator,
    ];
}

/// Where in its body a construct is written. Each place but the first starts
/// new blocks, and a value the body defined earlier has to reach them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// The body's own statements.
    Plain,
    /// After a `try` whose thrown error was caught.
    AfterCatch,
    /// In a `catch` block.
    InCatch,
    /// In a `finally` block.
    InFinally,
    /// In a loop.
    InLoop,
}

impl Place {
    const ALL: [Self; 5] = [
        Self::Plain,
        Self::AfterCatch,
        Self::InCatch,
        Self::InFinally,
        Self::InLoop,
    ];

    /// The statements that put `stmt` in this place.
    fn wrap(self, stmt: &str) -> String {
        const THROW: &str = "if (Base::flag()) { throw new LogicError('stop'); }";
        match self {
            Self::Plain => stmt.to_owned(),
            Self::AfterCatch => {
                format!("try {{ {THROW} }} catch (LogicError $e) {{ echo 0; }}\n{stmt}")
            }
            Self::InCatch => format!("try {{ {THROW} }} catch (LogicError $e) {{\n{stmt}\n}}"),
            Self::InFinally => format!("try {{ echo 0; }} finally {{\n{stmt}\n}}"),
            Self::InLoop => format!("int $i = 0;\nwhile ($i < 2) {{\n$i = $i + 1;\n{stmt}\n}}"),
        }
    }
}

/// A construct that reads the body around it: its statement form, and its
/// expression form where it has one. `{ret}` is what a `return` gives in the
/// body it lands in.
struct Construct {
    name: &'static str,
    stmt: &'static str,
    expr: Option<&'static str>,
}

const CONSTRUCTS: &[Construct] = &[
    Construct {
        name: "self call",
        stmt: "echo self::one();",
        expr: Some("self::one()"),
    },
    Construct {
        name: "static call",
        stmt: "echo static::one();",
        expr: Some("static::one()"),
    },
    Construct {
        name: "parent call",
        stmt: "echo parent::one();",
        expr: Some("parent::one()"),
    },
    Construct {
        name: "self constant",
        stmt: "echo self::K;",
        expr: Some("self::K"),
    },
    Construct {
        name: "static constant",
        stmt: "echo static::K;",
        expr: Some("static::K"),
    },
    Construct {
        name: "parent constant",
        stmt: "echo parent::K;",
        expr: Some("parent::K"),
    },
    Construct {
        name: "$this",
        stmt: "echo $this->two();",
        expr: Some("$this->two()"),
    },
    Construct {
        name: "new static",
        stmt: "Base $o = new static(); echo $o->two();",
        expr: Some("(new static())->two()"),
    },
    Construct {
        name: "captured variable",
        stmt: "echo $c;",
        expr: Some("$c"),
    },
    Construct {
        name: "yield",
        stmt: "yield 7;",
        expr: None,
    },
    Construct {
        name: "return",
        stmt: "if (Base::flag()) { return{ret}; }",
        expr: None,
    },
    Construct {
        name: "throw",
        stmt: "if (Base::flag()) { throw new LogicError('stop'); }",
        expr: None,
    },
    Construct {
        name: "try",
        stmt: "try { echo self::one(); } catch (LogicError $e) { echo static::K; } \
               finally { echo parent::K; }",
        expr: None,
    },
    Construct {
        name: "yield in try",
        stmt: "try { yield 1; } finally { echo self::K; }",
        expr: None,
    },
    Construct {
        name: "match",
        stmt: "echo match (static::K) { 1 => 'one', default => 'other' };",
        expr: Some("match (static::K) { 1 => 3, default => 4 }"),
    },
];

/// The program that puts `c` into `body` at `place`, or `None` where the
/// body has no such place: an expression body takes only an expression.
fn cell(body: Body, place: Place, c: &Construct) -> Option<String> {
    if matches!(body, Body::Arrow(_)) && place != Place::Plain {
        return None;
    }
    let stmt = place.wrap(c.stmt);
    let stmt = stmt.as_str();
    // What a body returns, as its own statements and the `return` value.
    fn wrap(host: Host, inner: &str) -> (String, String) {
        let ret = match host {
            Host::Method | Host::StaticMethod => " 1",
            _ => "",
        };
        let stmts = format!("int $c = 4;\n{}", inner.replace("{ret}", ret));
        match host {
            Host::Script => (stmts, String::new()),
            Host::Method | Host::StaticMethod | Host::Generator | Host::StaticGenerator => {
                let modifier = match host {
                    Host::StaticMethod | Host::StaticGenerator => "static ",
                    _ => "",
                };
                let (ty, tail) = match host {
                    Host::Generator | Host::StaticGenerator => ("Iterator<int>", "yield 0;"),
                    _ => ("int", "return 0;"),
                };
                (
                    String::new(),
                    format!("public {modifier}function body(): {ty}\n{{\n{stmts}\n{tail}\n}}"),
                )
            }
        }
    }
    let (script, member) = match body {
        Body::Script => wrap(Host::Script, stmt),
        Body::Method => wrap(Host::Method, stmt),
        Body::StaticMethod => wrap(Host::StaticMethod, stmt),
        Body::Generator => wrap(Host::Generator, stmt),
        Body::StaticGenerator => wrap(Host::StaticGenerator, stmt),
        Body::Block(host) => {
            let inner = stmt.replace("{ret}", " 1");
            let f = format!(
                "callable(): int $f = fn(): int => {{\n{inner}\nreturn 0;\n}};\necho $f();"
            );
            wrap(host, &f)
        }
        Body::Arrow(host) => {
            let f = format!("callable(): int $f = fn(): int => {};\necho $f();", c.expr?);
            wrap(host, &f)
        }
    };
    Some(format!(
        "<?nvs\n\
         class Base\n{{\n\
         public const int K = 1;\n\
         public static function one(): int {{ return 1; }}\n\
         public function two(): int {{ return 2; }}\n\
         public static function flag(): bool {{ return true; }}\n\
         }}\n\
         class Probe extends Base\n{{\n\
         public const int K = 2;\n\
         public static function one(): int {{ return 10; }}\n\
         {member}\n\
         }}\n\
         {script}\n"
    ))
}

/// Each construct that reads the body around it, in each kind of body and at
/// each place in it, through the whole compiler. A cell may fail to
/// type-check, since `$this` has no meaning in a static method, but no cell
/// panics, and a cell that checks is built. The cells run in parallel, one
/// thread per core.
///
/// This matrix is the check that the compiler never panics, because it runs in
/// seconds on every `cargo test`. **Declined:** a timed fuzz search as part of
/// that check. `bun nv fuzz` runs the `compile` target by hand.
#[test]
#[cfg_attr(miri, ignore = "runs the whole compiler over each cell")]
fn every_construct_compiles_in_every_body() {
    let mut bodies = vec![
        Body::Script,
        Body::Method,
        Body::StaticMethod,
        Body::Generator,
        Body::StaticGenerator,
    ];
    for host in Host::ALL {
        bodies.push(Body::Block(host));
        bodies.push(Body::Arrow(host));
    }
    let cells: Vec<(Body, Place, &Construct, String)> = bodies
        .iter()
        .flat_map(|&body| Place::ALL.into_iter().map(move |place| (body, place)))
        .flat_map(|(body, place)| {
            CONSTRUCTS
                .iter()
                .filter_map(move |c| cell(body, place, c).map(|program| (body, place, c, program)))
        })
        .collect();

    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let chunk = cells.len().div_ceil(threads);
    type Outcome<'c> = (Body, Place, &'c str, Result<crate::Compiled, String>);
    let outcomes: Vec<Outcome<'_>> = std::thread::scope(|scope| {
        let handles: Vec<_> = cells
            .chunks(chunk)
            .map(|part| {
                std::thread::Builder::new()
                    .stack_size(32 << 20)
                    .spawn_scoped(scope, move || {
                        part.iter()
                            .map(|(body, place, c, program)| {
                                let outcome = catch_unwind(AssertUnwindSafe(|| {
                                    crate::compile_source(program)
                                }));
                                let outcome = match outcome {
                                    Ok(Ok(compiled)) => Ok(compiled),
                                    Ok(Err(error)) => Err(format!("code generation: {error}")),
                                    Err(cause) => Err(format!("panic: {}", message(&*cause))),
                                };
                                (*body, *place, c.name, outcome)
                            })
                            .collect::<Vec<_>>()
                    })
                    .expect("a matrix thread starts")
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a matrix thread ends"))
            .collect()
    });

    let failed: Vec<String> = outcomes
        .iter()
        .filter_map(|(body, place, name, outcome)| {
            outcome
                .as_ref()
                .err()
                .map(|why| format!("{name} in {body:?}, {place:?}: {why}"))
        })
        .collect();
    assert!(
        failed.is_empty(),
        "{} of {} cells failed:\n{}",
        failed.len(),
        outcomes.len(),
        failed.join("\n")
    );

    // The cells a correct compiler builds. Each row below type-checks, so a
    // scaffold that stops compiling shows here, and not as a matrix that
    // checks nothing.
    let built = |body: Body, place: Place, name: &str| {
        outcomes.iter().any(|(b, p, n, o)| {
            *b == body && *p == place && *n == name && *o == Ok(crate::Compiled::Built)
        })
    };
    for (body, place, name) in [
        (Body::StaticGenerator, Place::Plain, "self call"),
        (Body::StaticGenerator, Place::Plain, "static call"),
        (Body::Generator, Place::Plain, "self call"),
        (Body::Generator, Place::Plain, "new static"),
        (Body::Method, Place::Plain, "try"),
        (Body::Method, Place::AfterCatch, "static constant"),
        (Body::Arrow(Host::Method), Place::Plain, "$this"),
    ] {
        assert!(
            built(body, place, name),
            "`{name}` in {body:?}, {place:?}, is expected to build"
        );
    }
}
