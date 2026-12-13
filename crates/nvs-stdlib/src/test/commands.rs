//! `Core\Test::answerProcess` and `Core\Test::sentCli`, with `Core\Test\SentCommand`: a test
//! gives a command its output and exit code, and reads the commands the program ran
//! (`rule:testing/an-outbound-call-is-answered-from-a-table`).
//!
//! The rows and the sent list are `nvs_runtime::AnswerTable`'s, beside the HTTP rows, and
//! `crate::process` reads them before it starts anything. The process rows have a switch of
//! their own: that type's docs say why.
//!
//! **What it spends:** one row per `answerProcess` call and one entry per command run while the
//! rows are armed, both freed with the test's context. `sentCli` builds one instance per entry
//! each time it is called, freed with the list it returns.

use nvs_runtime::{Fault, NvsArray, Tag, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    TextOrigin,
};

/// `Core\Test\SentCommand`'s fully-qualified name.
pub(crate) const SENT_COMMAND_NAME: &str = r"Core\Test\SentCommand";

/// [`SENT_COMMAND`]'s first slot: the path as the program wrote it.
const PATH_SLOT: usize = 0;
/// [`SENT_COMMAND`]'s second slot: the arguments, a list of `string`.
const ARGV_SLOT: usize = 1;

/// One reader: a member with no parameter.
const fn reader(
    name: &'static str,
    return_ty: CoreTy,
    symbol: &'static str,
    doc: &'static MethodDoc,
) -> CoreMethod {
    CoreMethod {
        name,
        names: &[],
        params: &[],
        defaults: &[],
        return_ty,
        text: TextOrigin::Clean(
            "A test's own program wrote this text, and the test reads it back.",
        )
        .on(&return_ty),
        symbol,
        doc: Some(doc),
    }
}

/// One command a program ran while a test answered its commands. Readonly, and nothing on it is
/// `tainted`, for the reason `Core\Test\SentRequest` gives: the program wrote it.
// rank: 481
pub(crate) const SENT_COMMAND: CoreClass = CoreClass {
    name: SENT_COMMAND_NAME,
    doc: Some(&SENT_COMMAND_CARD),
    methods: &[],
    instance: &[
        reader(
            "path",
            CoreTy::Str,
            "nvs_core_test_sent_command_path",
            &PATH_DOC,
        ),
        reader(
            "argv",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_test_sent_command_argv",
            &ARGV_DOC,
        ),
    ],
    slots: &["path", "argv"],
    constants: &[],
};

/// `Core\Test::answerProcess`' options. `stdout` and `stderr` take `string|bytes` for the reason
/// `answerHttp`'s `body` does: a command may write output that is not text.
pub(crate) const ANSWER_PROCESS: &[CoreOption] = &[
    CoreOption {
        name: "stdout",
        ty: CoreTy::Union(super::ANSWER_BODY),
        default: Const::Null,
    },
    CoreOption {
        name: "stderr",
        ty: CoreTy::Union(super::ANSWER_BODY),
        default: Const::Null,
    },
    CoreOption {
        name: "exitCode",
        ty: CoreTy::Int,
        default: Const::Int(0),
    },
];

/// `Core\Test::answerProcess`' reference card — `rule:core-api/reference-card`.
pub(crate) const ANSWER_PROCESS_DOC: MethodDoc = MethodDoc {
    short: "Gives a command a fake result. After the first call, `Core\\Process::run` and \
            `Core\\Process::spawn` start no program in this test. They return the result you \
            gave for the path. A path with no result throws an error.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The path the program passes to `Core\\Process::run` or \
                   `Core\\Process::spawn`, written the same way. \
                   `git` and `/usr/bin/git` are two different paths. A second call with the \
                   same path replaces the first result.",
            shape: &[],
        },
        ParamDoc {
            name: "stdout",
            desc: "What the command writes to its standard output. The default is empty.",
            shape: &[],
        },
        ParamDoc {
            name: "stderr",
            desc: "What the command writes to its standard error. The default is empty.",
            shape: &[],
        },
        ParamDoc {
            name: "exitCode",
            desc: "The exit code the command returns. The default is `0`.",
            shape: &[],
        },
    ],
    ret: "Nothing. Each call adds one result.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The call runs in a request, a job or a scheduled task of a server. Or \
               `exitCode` is outside the range of a 32-bit integer.",
    }],
};

/// `Core\Test::sentCli`' reference card — `rule:core-api/reference-card`.
pub(crate) const SENT_CLI_DOC: MethodDoc = MethodDoc {
    short: "Returns every command the program ran after the first `Core\\Test::answerProcess` \
            call. A command with no result is in the list too.",
    params: &[],
    ret: "One `Core\\Test\\SentCommand` for each command, in the order the program ran them. The \
          list is empty when the program ran nothing.",
    errors: &[],
};

/// `Core\Test\SentCommand`'s class card — `rule:core-api/reference-card`.
const SENT_COMMAND_CARD: ClassDoc = ClassDoc {
    short: "One command the program ran in a test. `Core\\Test::sentCli` returns a list of them. \
            `path()` and `argv()` return what the program passed to `Core\\Process::run` or \
            `Core\\Process::spawn`. You \
            cannot create one yourself.",
};

/// `Core\Test\SentCommand::path`'s reference card — `rule:core-api/reference-card`.
const PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the path of the command, as the program wrote it.",
    params: &[],
    ret: "The path, such as `/usr/bin/git`.",
    errors: &[],
};

/// `Core\Test\SentCommand::argv`'s reference card — `rule:core-api/reference-card`.
const ARGV_DOC: MethodDoc = MethodDoc {
    short: "Returns the arguments of the command, in order. The path is not in the list.",
    params: &[],
    ret: "A list of strings, such as `['status', '--short']`. The list is empty for a command \
          with no arguments.",
    errors: &[],
};

nvs_runtime::nvs_helper! {
    /// `Core\Test::answerProcess(string $path, {stdout?, stderr?, exitCode?}): void` — adds one
    /// row to the context's [`nvs_runtime::AnswerTable`], which arms its process switch.
    ///
    /// **A call in work a server runs throws** (`super::not_in_a_server`), for `answerHttp`'s
    /// reason: a served program would then return output no program wrote.
    fn nvs_core_test_answer_process(ctx, args: [4]) {
        let member = "Core\\Test::answerProcess";
        super::not_in_a_server(ctx, member)?;
        let path = args[0].as_text().ok_or_else(|| {
            // Unreachable from source: the row's first parameter is `CoreTy::Text`.
            Fault::fatal(format!("{member} expected a `string` path, got tag {}", args[0].tag_byte()))
        })?;
        let exit_code = args[3].as_int().ok_or_else(|| {
            // Unreachable from source: the option is `CoreTy::Int`.
            Fault::fatal(format!("{member} expected an `int` exitCode, got tag {}", args[3].tag_byte()))
        })?;
        if i32::try_from(exit_code).is_err() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}(): an exit code is a 32-bit integer, so it is between {} and {}. \
                     It is {exit_code}.",
                    i32::MIN,
                    i32::MAX
                ),
            ));
        }
        let output = |value: Value| -> Vec<u8> {
            match value.tag() {
                Some(Tag::Str | Tag::Bytes) => value
                    .as_bytes()
                    .or_else(|| value.as_text().map(str::as_bytes))
                    .unwrap_or_default()
                    .to_vec(),
                _ => Vec::new(),
            }
        };
        ctx.faked_http_mut().answer_process(nvs_runtime::ProcessAnswer {
            path: path.to_owned(),
            stdout: output(args[1]),
            stderr: output(args[2]),
            exit_code,
        });
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::sentCli(): array<Core\Test\SentCommand>` — what the program ran while the
    /// process rows were armed, oldest first. The records are built here, as `sentHttp` builds
    /// its own, so the table stays plain data.
    fn nvs_core_test_sent_cli(ctx, args: [0]) {
        let _ = args;
        let mut out = NvsArray::new();
        for sent in ctx.faked_http().sent_processes() {
            let mut argv = NvsArray::new();
            for arg in &sent.argv {
                argv.append(Value::text(arg));
            }
            out.append(crate::instance::build(
                &SENT_COMMAND,
                [Value::text(&sent.path), Value::array(argv)],
            ));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentCommand::path(): string`.
    fn nvs_core_test_sent_command_path(_ctx, args: [1]) {
        crate::instance::read_slot(args, &SENT_COMMAND, PATH_SLOT, "path")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentCommand::argv(): array<string>`.
    fn nvs_core_test_sent_command_argv(_ctx, args: [1]) {
        crate::instance::read_slot(args, &SENT_COMMAND, ARGV_SLOT, "argv")
    }
}

/// The row a command is answered from, or `None` when no
/// test answered a command in this context and the program starts a real one.
///
/// Under armed rows, the grant is judged first by [`nvs_runtime::capability::exec_judged`], so a
/// test cannot reach a program its code could not start. Then the command is recorded, whether
/// a row answers it or not, so `sentCli` also shows a call that threw.
///
/// # Errors
///
/// The door's refusals, and a `LogicError` naming `path` when no row answers it.
pub(crate) fn answered(
    ctx: &mut nvs_runtime::Ctx,
    path: &str,
    argv: &[String],
    launch: &nvs_runtime::capability::Launch<'_>,
    member: &str,
) -> Result<Option<nvs_runtime::ProcessAnswer>, Fault> {
    if !ctx.faked_http().is_process_armed() {
        return Ok(None);
    }
    nvs_runtime::capability::exec_judged(ctx, std::path::Path::new(path), launch, member)?;
    ctx.faked_http_mut()
        .record_process(nvs_runtime::ProcessSent {
            path: path.to_owned(),
            argv: argv.to_vec(),
        });
    let Some(row) = ctx.faked_http().process_for(path) else {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{member}(): this test gave no result for `{path}`. After the first \
                 `Core\\Test::answerProcess`, every command needs a result.\nhelp: call \
                 `Core\\Test::answerProcess('{path}')` before the command runs"
            ),
        ));
    };
    Ok(Some(row.clone()))
}

/// The address of one of this module's symbols, or `None` for a symbol of another module.
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_test_answer_process" => (nvs_core_test_answer_process as *const ()).cast(),
        "nvs_core_test_sent_cli" => (nvs_core_test_sent_cli as *const ()).cast(),
        "nvs_core_test_sent_command_path" => (nvs_core_test_sent_command_path as *const ()).cast(),
        "nvs_core_test_sent_command_argv" => (nvs_core_test_sent_command_argv as *const ()).cast(),
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::Ctx;

    fn dropped(value: Value) {
        #[expect(unsafe_code, reason = "the caller owns the reference it releases")]
        // SAFETY: each value is one this test made or a member returned to it,
        // and nothing reads it after this call.
        unsafe {
            value.release();
        }
    }

    /// Calls `member` and returns the error's message, or `None` when it returned.
    fn refused(ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]) -> Option<String> {
        match nvs_runtime::call(member, ctx, args) {
            Ok(value) => {
                dropped(value);
                None
            }
            Err(_) => Some(ctx.take_pending().expect("an error says why").into_owned()),
        }
    }

    /// Each `answerProcess` call adds one row, matched on the path exactly, and a later row for
    /// a path replaces the earlier one. An exit code past 32 bits throws, and a served request
    /// throws and arms nothing.
    // covers: Core\Test::answerProcess
    #[test]
    fn answer_process_adds_a_row_and_throws_in_a_served_request() {
        let member = nvs_core_test_answer_process::HELPER;
        let path = Value::text("/opt/none/git");
        let first = Value::text("first\n");
        let second = Value::text("main\n");
        let warning = Value::text("warning\n");

        let mut ctx = Ctx::buffered();
        assert!(!ctx.faked_http().is_process_armed(), "no row yet");
        assert_eq!(
            refused(
                &mut ctx,
                member,
                &[path, first, Value::null(), Value::int(0)]
            ),
            None
        );
        assert_eq!(
            refused(&mut ctx, member, &[path, second, warning, Value::int(3)]),
            None
        );
        assert!(ctx.faked_http().is_process_armed());
        let row = ctx
            .faked_http()
            .process_for("/opt/none/git")
            .expect("the row for the path");
        assert_eq!(
            row.stdout, b"main\n",
            "the later row replaces the earlier one"
        );
        assert_eq!(row.stderr, b"warning\n");
        assert_eq!(row.exit_code, 3);
        assert!(
            ctx.faked_http().process_for("git").is_none(),
            "a path matches only as it was written"
        );

        let too_big = Value::int(i64::from(i32::MAX) + 1);
        let why = refused(
            &mut ctx,
            member,
            &[path, Value::null(), Value::null(), too_big],
        )
        .expect("an exit code past 32 bits throws");
        assert!(why.contains("32-bit integer"), "{why}");

        let mut served = Ctx::buffered();
        served.set_inbound(nvs_runtime::Inbound::new("GET", "/", ""));
        let why = refused(
            &mut served,
            member,
            &[path, first, Value::null(), Value::int(0)],
        )
        .expect("a served request throws");
        assert!(why.contains("Core\\Test::answerProcess"), "{why}");
        assert!(
            !served.faked_http().is_process_armed(),
            "a refused call arms nothing"
        );

        for value in [path, first, second, warning] {
            dropped(value);
        }
    }

    /// `sentCli` returns one `Core\Test\SentCommand` per recorded command, oldest first. Its
    /// `path` and `argv` return what the program wrote, and reading the list twice returns the
    /// same records. A receiver that is not a record throws from both members.
    // covers: Core\Test::sentCli, Core\Test\SentCommand::path, Core\Test\SentCommand::argv
    #[test]
    fn sent_cli_returns_each_command_with_its_path_and_arguments() {
        fn sent(ctx: &mut Ctx) -> Vec<String> {
            let list = nvs_runtime::call(nvs_core_test_sent_cli::HELPER, ctx, &[] as &[Value])
                .expect("reading the list cannot fail");
            let mut seen = Vec::new();
            let mut index = 0_i64;
            while let Some(record) =
                crate::arr::borrowed(list.array_ptr().expect("a list")).get_index(index)
            {
                let path =
                    nvs_runtime::call(nvs_core_test_sent_command_path::HELPER, ctx, &[record])
                        .expect("reading the path cannot fail");
                let argv =
                    nvs_runtime::call(nvs_core_test_sent_command_argv::HELPER, ctx, &[record])
                        .expect("reading the arguments cannot fail");
                let args = crate::arr::borrowed(argv.array_ptr().expect("a list of strings"));
                let mut words = Vec::new();
                let mut at = 0_i64;
                while let Some(word) = args.get_index(at) {
                    words.push(word.as_text().expect("an argument is a string").to_owned());
                    at += 1;
                }
                seen.push(format!(
                    "{} [{}]",
                    path.as_text().expect("the path is a string"),
                    words.join(",")
                ));
                dropped(path);
                dropped(argv);
                index += 1;
            }
            dropped(list);
            seen
        }

        let mut ctx = Ctx::buffered();
        assert!(sent(&mut ctx).is_empty(), "nothing ran yet");
        ctx.faked_http_mut()
            .record_process(nvs_runtime::ProcessSent {
                path: "/opt/none/git".into(),
                argv: vec!["status".into(), "--short".into()],
            });
        ctx.faked_http_mut()
            .record_process(nvs_runtime::ProcessSent {
                path: "hg".into(),
                argv: Vec::new(),
            });
        let expected = ["/opt/none/git [status,--short]", "hg []"];
        assert_eq!(sent(&mut ctx), expected, "each command keeps its place");
        assert_eq!(
            sent(&mut ctx),
            expected,
            "reading the list does not consume it"
        );

        let stranger = Value::int(7);
        for member in [
            nvs_core_test_sent_command_path::HELPER,
            nvs_core_test_sent_command_argv::HELPER,
        ] {
            assert!(
                refused(&mut ctx, member, &[stranger]).is_some(),
                "a receiver that is not a record throws"
            );
        }
    }
}
