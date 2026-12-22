cd programs && cargo fmt --check && cargo clippy --all-targets --locked -q -- -D warnings && cargo test --locked -q
