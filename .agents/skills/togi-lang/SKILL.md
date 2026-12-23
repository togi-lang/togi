---
name: togi-lang
description: Write, check, format, and debug .tg and .tgx code with togi and sumu. Use when you edit, fix, test, or run a .tg or .tgx file, or when a togi or sumu command reports an error in one.
---

# togi

You write `.tg` and `.tgx` files for the togi compiler and check them with the sumu CLI. Read `docs/cheatsheet.md` for the TypeScript to togi mapping. Read `docs/syntax.md` for the full grammar. Both files hold the facts. This skill only holds the loop.

## Edit and check loop

1. If you do not know the togi form for a construct, read the matching section in `docs/cheatsheet.md` before you write it from TypeScript habit. You are done with this step when you can name the togi form you will write.
2. Run `sumu check <path> --json`. You can also run `togi check <path> --json` when you want the compiler CLI alone. Fix the first error in the array. Use its `code` to look the rule up, its `range` and `line` and `column` to find the spot, and its `hint` for the suggested fix. Re-run the check when the first error is gone.
3. Run `sumu fmt <path>` and then `sumu lint <path> --json`. Fix every error the lint array reports. Warnings stay unless you pass `--deny-warnings`.
4. Run `sumu test <path>` for a file with tests, or `sumu run <file>` for a program. You are done when the command exits 0.

## Two-try rule

If two edits do not clear one error, stop guessing. Read `docs/syntax.md` or the ADR for that area in `docs/adr/`. Then log the mistake in `docs/audit/togi-writing-log.md` with the compiler message copied word for word. Return to step 2 of the loop after you read.

## Exit codes and JSON fields

Both CLIs exit 0 when the command passes. Both exit 1 when the check or lint run reports errors. Both exit 2 on a usage error or a file you cannot read.

Each object in a `--json` array has `file`, `code`, `severity`, `message`, `line`, `column`, `range`, `hint`, and `related`. The `range` object has `start` and `end` byte offsets. The `hint` field holds the diagnostic's hint, or the message of its first fix, or `null`. Each `related` entry has `file`, `message`, `line`, `column`, and a `range` of the same shape (for example the first definition of a duplicate item). A related entry can point into another file of the package. Its `line` and `column` are `null` when that file's source is not loaded. For `togi/missing-effects` and `togi/unhandled-effect`, `related` holds the steps from the function to the origin of the effect. For more than eight steps, it holds the first four and the last four.

`check --json` and `build --json` also include `fixes`. `lint --json` omits `fixes`. Each entry in `fixes` has `message`, `safety` (`exact` or `suggestion`), and `edits` (`start`, `end`, and `replacement`).
