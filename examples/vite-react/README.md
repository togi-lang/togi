# Vite + React + StyleX TodoMVC

A TodoMVC app written entirely in `.tg` and `.tgx` with React, StyleX, and `@togi-lang/unplugin`.

## Structure

- `src/store.tg`: `Filter` and `Todo` types (`#[derive(Eq, Decode, Encode, Inspect)]`), pure state updates, `localStorage` decoding, and `#[test]` unit tests.
- `src/App.tgx`: top-level React state (`useState`, `useEffect`) and layout.
- `src/components/TodoHeader.tgx`: title, new-todo input, and toggle-all control.
- `src/components/TodoItem.tgx`: single todo row with checkbox, double-click inline edit, and delete button.
- `src/components/TodoFooter.tgx`: active item count, filter tabs, and clear-completed button.
- `src/main.tgx`: React root mount referenced directly by `index.html`.

## Commands

Build the `togi` and `sumu` binaries from the repository root first (`cargo build -p togi_cli -p sumu_cli`), then run:

```bash
pnpm --dir examples/vite-react dev     # start Vite dev server
pnpm --dir examples/vite-react build   # build JS bundle and extracted StyleX CSS
sumu check examples/vite-react         # type-check all .tg and .tgx files
sumu test examples/vite-react          # run #[test] unit tests in src/store.tg
sumu lint examples/vite-react          # lint all .tg and .tgx files
```
