# Vite + React TodoMVC

A TodoMVC app with its store and UI written in togi, mounted from TypeScript, and styled with StyleX.

From the repository root:

```sh
pnpm install
cargo build -p togi_cli -p sumu_cli
pnpm --dir examples/vite-react dev
pnpm --dir examples/vite-react build
cargo run -p sumu_cli -- test examples/vite-react
```

The Vite config uses `target/debug/togi` by default. Set `TOGI_BIN` if your binary is elsewhere.
