# Default: list available recipes
default:
    @just --list

# Run the full repo guardrail: Rust clippy, frontend build/typecheck, and all tests
check: lint build test

# Lint Rust targets with warnings denied
lint:
    cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings

# Typecheck and build the frontend bundle
build:
    npm run build

# Run all frontend and Rust tests
test: test-ui test-rust

# Run frontend Vitest suite
test-ui:
    npm test

# Run Rust unit and integration tests
test-rust:
    cargo test --manifest-path src-tauri/Cargo.toml

# Launch the Tauri desktop app in dev mode
dev:
    npm run tauri dev

# Download and verify bundled offline TinyASR models
fetch-models:
    bash scripts/fetch-models.sh

# Create an isolated git worktree with node_modules and models symlinked
worktree branch dir base="main":
    bash scripts/new-worktree.sh "{{branch}}" "{{dir}}" "{{base}}"
